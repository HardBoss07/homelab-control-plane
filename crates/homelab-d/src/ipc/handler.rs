//! IPC request dispatch to daemon operations.

use std::sync::Arc;

use hl_ipc::{IpcFailure, IpcRequest, IpcResponse};

use crate::context::DaemonContext;
use crate::error::DaemonError;

pub(super) async fn handle_request(
    context: &Arc<DaemonContext>,
    request: IpcRequest,
) -> IpcResponse {
    match request {
        IpcRequest::Status => IpcResponse::Status {
            state: context.state_snapshot().await,
        },
        IpcRequest::Reconcile => match crate::scheduler::reconcile_pass(context).await {
            Ok(summary) => IpcResponse::Reconcile { summary },
            Err(error) => failed(error),
        },
        IpcRequest::DeployStack { stack } => {
            match context
                .deploy_stack(&stack, crate::state::TriggerSource::Manual)
                .await
            {
                Ok(record) => IpcResponse::Deployed { record },
                Err(error) => failed(error),
            }
        }
        IpcRequest::UpdateStack { stack } => match context.update_stack(&stack, "ipc").await {
            Ok(outcome) => IpcResponse::Updated { outcome },
            Err(error) => failed(error),
        },
        IpcRequest::Rollback { stack, actor } => {
            match context.rollback_stack(&stack, &actor, false).await {
                Ok(record) => IpcResponse::RolledBack { record },
                Err(error) => failed(error),
            }
        }
        IpcRequest::Backup => {
            let credentials = match context.backup_credentials_now().await {
                Ok(Some(credentials)) => credentials,
                Ok(None) => {
                    return IpcResponse::Failed {
                        error: IpcFailure::MissingCredentials {
                            context: "backup credentials are not configured".to_owned(),
                        },
                    };
                }
                Err(error) => return failed(error),
            };
            let (repository, password) = (credentials.repository, credentials.password);
            match crate::scheduler::backup_pass(context, repository, password).await {
                Ok(report) => IpcResponse::Backup {
                    detail: format!(
                        "backup completed for {} hooked stack(s)",
                        report.stacks_hooked.len()
                    ),
                },
                Err(error) => failed(error),
            }
        }
    }
}

fn failed(error: DaemonError) -> IpcResponse {
    IpcResponse::Failed {
        error: IpcFailure::from(error),
    }
}
