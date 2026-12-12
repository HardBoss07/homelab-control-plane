//! IPC request dispatch to daemon operations.

use std::sync::Arc;

use super::{IpcRequest, IpcResponse};
use crate::context::DaemonContext;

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
            Err(error) => IpcResponse::Error {
                message: error.to_string(),
            },
        },
        IpcRequest::DeployStack { stack } => {
            match context
                .deploy_stack(&stack, crate::state::TriggerSource::Manual)
                .await
            {
                Ok(record) => IpcResponse::Deployed { record },
                Err(error) => IpcResponse::Error {
                    message: error.to_string(),
                },
            }
        }
        IpcRequest::UpdateStack { stack } => match context.update_stack(&stack).await {
            Ok(outcome) => IpcResponse::Updated { outcome },
            Err(error) => IpcResponse::Error {
                message: error.to_string(),
            },
        },
        IpcRequest::Rollback { stack, actor } => match context.rollback_stack(&stack, &actor).await
        {
            Ok(record) => IpcResponse::RolledBack { record },
            Err(error) => IpcResponse::Error {
                message: error.to_string(),
            },
        },
        IpcRequest::Backup => {
            let credentials = match context.backup_credentials_now().await {
                Ok(Some(credentials)) => credentials,
                Ok(None) => {
                    return IpcResponse::Error {
                        message: "backup credentials are not configured".into(),
                    };
                }
                Err(error) => {
                    return IpcResponse::Error {
                        message: error.to_string(),
                    };
                }
            };
            let (repository, password) = (credentials.repository, credentials.password);
            match crate::scheduler::backup_pass(context, repository, password).await {
                Ok(report) => IpcResponse::Backup {
                    detail: format!(
                        "backup completed for {} hooked stack(s)",
                        report.stacks_hooked.len()
                    ),
                },
                Err(error) => IpcResponse::Error {
                    message: error.to_string(),
                },
            }
        }
    }
}
