//! ControlClient behavior with an injectable mock sink.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use anyhow::{Result, bail};
use hl_ipc::{
    ControlClient, ControlSink, DaemonState, DeploymentRecord, IpcError, IpcFailure, IpcRequest,
    IpcResponse, ReconcileSummary, TriggerSource, UpdateOutcome,
};

#[derive(Debug, Default)]
struct MockSink {
    requests: Mutex<Vec<IpcRequest>>,
    responses: Mutex<VecDeque<Result<IpcResponse, IpcError>>>,
}

impl MockSink {
    fn with_responses(responses: Vec<Result<IpcResponse, IpcError>>) -> Arc<Self> {
        Arc::new(Self {
            requests: Mutex::new(Vec::new()),
            responses: Mutex::new(responses.into()),
        })
    }

    fn requests(&self) -> Vec<IpcRequest> {
        match self.requests.lock() {
            Ok(guard) => guard.clone(),
            Err(_) => Vec::new(),
        }
    }
}

impl ControlSink for MockSink {
    fn exchange(&self, request: &IpcRequest) -> Result<IpcResponse, IpcError> {
        if let Ok(mut requests) = self.requests.lock() {
            requests.push(request.clone());
        }
        match self.responses.lock() {
            Ok(mut responses) => responses.pop_front().unwrap_or(Err(IpcError::Closed)),
            Err(_) => Err(IpcError::Closed),
        }
    }
}

fn record() -> DeploymentRecord {
    DeploymentRecord {
        image: "ghcr.io/example/web-app:latest".to_owned(),
        digest: "sha256:abc".to_owned(),
        timestamp: 7,
        trigger: TriggerSource::Manual,
    }
}

#[test]
fn status_deploy_and_backup_success_paths() -> Result<()> {
    let state = DaemonState::default();
    let deployed = record();
    let sink = MockSink::with_responses(vec![
        Ok(IpcResponse::Status {
            state: state.clone(),
        }),
        Ok(IpcResponse::Deployed {
            record: deployed.clone(),
        }),
        Ok(IpcResponse::Backup {
            detail: "backup completed".to_owned(),
        }),
    ]);
    let client = ControlClient::new(sink.clone());

    assert_eq!(client.status()?, state);
    assert_eq!(client.deploy("web_app")?, deployed);
    assert_eq!(client.backup()?, "backup completed");
    assert_eq!(
        sink.requests(),
        vec![
            IpcRequest::Status,
            IpcRequest::DeployStack {
                stack: "web_app".to_owned(),
            },
            IpcRequest::Backup,
        ]
    );
    Ok(())
}

#[test]
fn reconcile_update_and_rollback_success_paths() -> Result<()> {
    let summary = ReconcileSummary {
        local_repaired: true,
        tunnel_rules: 1,
        dns_changes: 2,
        access_policies: 3,
    };
    let outcome = UpdateOutcome {
        stack: "web_app".to_owned(),
        previous_digest: Some("sha256:old".to_owned()),
        digest: "sha256:new".to_owned(),
        changed: true,
        rolled_back: false,
    };
    let rolled_back = record();
    let sink = MockSink::with_responses(vec![
        Ok(IpcResponse::Reconcile { summary }),
        Ok(IpcResponse::Updated {
            outcome: outcome.clone(),
        }),
        Ok(IpcResponse::RolledBack {
            record: rolled_back.clone(),
        }),
    ]);
    let client = ControlClient::new(sink.clone());

    assert_eq!(client.reconcile()?, summary);
    assert_eq!(client.update("web_app")?, outcome);
    assert_eq!(client.rollback("web_app", "operator")?, rolled_back);
    assert_eq!(
        sink.requests(),
        vec![
            IpcRequest::Reconcile,
            IpcRequest::UpdateStack {
                stack: "web_app".to_owned(),
            },
            IpcRequest::Rollback {
                stack: "web_app".to_owned(),
                actor: "operator".to_owned(),
            },
        ]
    );
    Ok(())
}

#[test]
fn reported_failure_propagates_ipc_error() {
    let failure = IpcFailure::MissingCredentials {
        context: "admin.CF_API_TOKEN".to_owned(),
    };
    let sink = MockSink::with_responses(vec![Err(IpcError::Reported {
        source: failure.clone(),
    })]);
    let client = ControlClient::new(sink);
    assert_eq!(
        client.deploy("web_app").err(),
        Some(IpcError::Reported { source: failure })
    );
}

#[test]
fn mismatched_response_variant_surfaces_unexpected() -> Result<()> {
    let sink = MockSink::with_responses(vec![Ok(IpcResponse::Backup {
        detail: "wrong variant".to_owned(),
    })]);
    let client = ControlClient::new(sink);
    match client.status() {
        Err(IpcError::Unexpected(detail)) => {
            assert!(detail.contains("Backup"));
            Ok(())
        }
        other => bail!("expected unexpected-response error, got {other:?}"),
    }
}

#[test]
fn exchange_returns_raw_wire_response() -> Result<()> {
    let response = IpcResponse::Backup {
        detail: "raw".to_owned(),
    };
    let sink = MockSink::with_responses(vec![Ok(response.clone())]);
    let client = ControlClient::new(sink);
    assert_eq!(client.exchange(&IpcRequest::Backup)?, response);
    Ok(())
}

#[test]
fn sink_returned_failed_response_is_normalized_to_reported_error() {
    let failure = IpcFailure::Stack {
        stack: "web_app".to_owned(),
        detail: "compose up failed".to_owned(),
    };
    let sink = MockSink::with_responses(vec![
        Ok(IpcResponse::Failed {
            error: failure.clone(),
        }),
        Ok(IpcResponse::Failed {
            error: failure.clone(),
        }),
    ]);
    let client = ControlClient::new(sink);
    let raw = IpcRequest::Rollback {
        stack: "web_app".to_owned(),
        actor: "operator".to_owned(),
    };
    assert_eq!(
        client.exchange(&raw),
        Err(IpcError::Reported {
            source: failure.clone()
        })
    );
    assert_eq!(
        client.rollback("web_app", "operator"),
        Err(IpcError::Reported { source: failure })
    );
}
