//! Wire request and response serialization round-trips.

use std::path::PathBuf;

use anyhow::Result;
use hl_ipc::{
    DaemonState, DeploymentRecord, IpcFailure, IpcRequest, IpcResponse, ReconcileSummary,
    TriggerSource, UpdateOutcome,
};

fn sample_record() -> DeploymentRecord {
    DeploymentRecord {
        image: "ghcr.io/example/web-app:latest".to_owned(),
        digest: "sha256:abc123".to_owned(),
        timestamp: 42,
        trigger: TriggerSource::Manual,
    }
}

fn sample_state() -> DaemonState {
    let mut state = DaemonState::default();
    state
        .deployments
        .insert("web_app".to_owned(), vec![sample_record()]);
    state.last_reconcile = Some(100);
    state.last_backup = Some(200);
    state.last_verify = Some(300);
    state.verified_snapshots = Some(4);
    state.update_runs.insert("web_app".to_owned(), 400);
    state
}

#[test]
fn requests_round_trip_with_stable_wire_tags() -> Result<()> {
    let cases = [
        (IpcRequest::Status, "status"),
        (IpcRequest::Reconcile, "reconcile"),
        (
            IpcRequest::DeployStack {
                stack: "web_app".to_owned(),
            },
            "deploy-stack",
        ),
        (
            IpcRequest::UpdateStack {
                stack: "web_app".to_owned(),
            },
            "update-stack",
        ),
        (
            IpcRequest::Rollback {
                stack: "web_app".to_owned(),
                actor: "operator".to_owned(),
            },
            "rollback",
        ),
        (IpcRequest::Backup, "backup"),
    ];

    for (request, tag) in cases {
        let encoded = serde_json::to_string(&request)?;
        let value: serde_json::Value = serde_json::from_str(&encoded)?;
        assert_eq!(value["command"], tag);
        let decoded: IpcRequest = serde_json::from_str(&encoded)?;
        assert_eq!(decoded, request);
    }
    Ok(())
}

#[test]
fn response_variants_round_trip_with_stable_wire_tags() -> Result<()> {
    let record = sample_record();
    let state = sample_state();
    let summary = ReconcileSummary {
        local_repaired: true,
        tunnel_rules: 2,
        dns_changes: 1,
        access_policies: 3,
    };
    let outcome = UpdateOutcome {
        stack: "web_app".to_owned(),
        previous_digest: Some("sha256:old".to_owned()),
        digest: "sha256:new".to_owned(),
        changed: true,
        rolled_back: false,
    };
    let cases = [
        (IpcResponse::Status { state }, "status"),
        (IpcResponse::Reconcile { summary }, "reconcile"),
        (
            IpcResponse::Deployed {
                record: record.clone(),
            },
            "deployed",
        ),
        (IpcResponse::Updated { outcome }, "updated"),
        (IpcResponse::RolledBack { record }, "rolled-back"),
        (
            IpcResponse::Backup {
                detail: "backup completed".to_owned(),
            },
            "backup",
        ),
    ];

    for (response, tag) in cases {
        let encoded = serde_json::to_string(&response)?;
        let value: serde_json::Value = serde_json::from_str(&encoded)?;
        assert_eq!(value["result"], tag);
        let decoded: IpcResponse = serde_json::from_str(&encoded)?;
        assert_eq!(decoded, response);
    }
    Ok(())
}

#[test]
fn failed_responses_round_trip_every_ipc_failure_variant() -> Result<()> {
    let failures = [
        (
            IpcFailure::MissingStack {
                stack: "web_app".to_owned(),
            },
            "missing-stack",
        ),
        (
            IpcFailure::MissingCredentials {
                context: "admin.CF_API_TOKEN".to_owned(),
            },
            "missing-credentials",
        ),
        (
            IpcFailure::Stack {
                stack: "web_app".to_owned(),
                detail: "compose failed".to_owned(),
            },
            "stack",
        ),
        (
            IpcFailure::Operation {
                detail: "backup failed".to_owned(),
            },
            "operation",
        ),
        (
            IpcFailure::Io {
                path: PathBuf::from("/srv/homelab/runtime/state.json"),
                detail: "permission denied".to_owned(),
            },
            "io",
        ),
        (
            IpcFailure::Protocol {
                detail: "malformed frame".to_owned(),
            },
            "protocol",
        ),
    ];

    for (failure, kind) in failures {
        let response = IpcResponse::Failed {
            error: failure.clone(),
        };
        let encoded = serde_json::to_string(&response)?;
        let value: serde_json::Value = serde_json::from_str(&encoded)?;
        assert_eq!(value["result"], "failed");
        assert_eq!(value["error"]["kind"], kind);
        let decoded: IpcResponse = serde_json::from_str(&encoded)?;
        assert_eq!(decoded, response);
    }
    Ok(())
}

#[test]
fn state_payload_round_trips_with_sparse_fields() -> Result<()> {
    let state = sample_state();
    let encoded = serde_json::to_string(&state)?;
    let decoded: DaemonState = serde_json::from_str(&encoded)?;
    assert_eq!(decoded, state);
    let default_encoded = serde_json::to_string(&DaemonState::default())?;
    assert_eq!(default_encoded, r#"{"deployments":{}}"#);
    Ok(())
}
