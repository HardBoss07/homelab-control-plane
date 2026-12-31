//! Operator-triggered restic backup run for every configured stack.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, WebState, actor_header, verify_totp};
use crate::audit::{AuditEvent, AuditKind};
use crate::error::DaemonError;

/// Request body for one backup run. The TOTP code gates the run.
#[derive(Deserialize)]
pub(super) struct BackupBody {
    #[serde(default)]
    totp: Option<String>,
}

pub(super) async fn run(
    State(state): State<Arc<WebState>>,
    headers: HeaderMap,
    body: Option<Json<BackupBody>>,
) -> Result<Json<Value>, ApiError> {
    // The manifest policy is checked before any TOTP window is consumed, so
    // unconfigured or disabled backups reject without burning a code.
    let manifest = state.context.manifest_snapshot().await;
    let Some(policy) = manifest.backup.as_ref() else {
        return Err(ApiError::conflict(
            "backup_not_configured",
            "backups are not configured in homelab.toml",
        ));
    };
    if !policy.enabled {
        return Err(ApiError::conflict(
            "backup_disabled",
            "backups are disabled in homelab.toml",
        ));
    }

    let code = match body {
        Some(body) => body.0.totp.unwrap_or_default(),
        None => String::new(),
    };
    if code.trim().is_empty() {
        return Err(ApiError::validation(
            "totp",
            "a current 6-digit TOTP code is required",
        ));
    }
    verify_totp(&state, code.trim()).await?;

    let actor = actor_header(&headers);
    let report = match run_backup(&state, &manifest).await {
        Ok(report) => report,
        Err(error) => {
            let detail = format!("operator backup failed: {}", error.redacted_message());
            if let Err(audit_error) = state
                .context
                .audit()
                .append(&AuditEvent::new(AuditKind::Backup, None, detail).with_actor(&actor))
            {
                tracing::error!(%audit_error, "failed to record failed backup audit event");
            }
            return Err(error);
        }
    };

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

async fn run_backup(
    state: &Arc<WebState>,
    manifest: &hl_core::Manifest,
) -> Result<hl_backup::BackupReport, ApiError> {
    // One backup at a time. The same lock guards the scheduler pass and
    // the update pre-backup, so two runs never race the staging purge.
    let _guard = state.context.backup_lock().lock().await;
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
    let layout = state.layout().clone();
    let manifest = manifest.clone();
    let runner = state.context.backup_runner().clone();
    tokio::task::spawn_blocking(move || {
        hl_backup::run_backup(&layout, &manifest, &credentials, runner.as_ref())
    })
    .await
    .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?
    .map_err(ApiError::from)
}
