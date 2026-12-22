//! Operator-triggered restic backup run for every configured stack.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde_json::{Value, json};

use super::{ApiError, WebState, actor_header};
use crate::audit::{AuditEvent, AuditKind};
use crate::error::DaemonError;

pub(super) async fn run(
    State(state): State<Arc<WebState>>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let credentials =
        state
            .context
            .require_backup_credentials()
            .await
            .map_err(|error| match error {
                DaemonError::Ipc(detail) => {
                    ApiError::conflict("missing_backup_credentials", detail)
                }
                other => ApiError::from(other),
            })?;
    let manifest = state.context.manifest_snapshot().await;
    let layout = state.layout().clone();
    let report = tokio::task::spawn_blocking(move || {
        hl_backup::run_backup(&layout, &manifest, &credentials, &hl_backup::SystemRunner)
    })
    .await
    .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?
    .map_err(ApiError::from)?;

    let actor = actor_header(&headers);
    state.context.audit().append(
        &AuditEvent::new(
            AuditKind::Backup,
            None,
            format!(
                "operator backup completed ({} stacks hooked, pruned: {})",
                report.stacks_hooked.len(),
                report.pruned
            ),
        )
        .with_actor(&actor),
    )?;
    Ok(Json(json!({
        "stacks_hooked": report.stacks_hooked,
        "staging_purged": report.staging_purged,
        "pruned": report.pruned,
        "actor": actor,
        "backup": true,
    })))
}
