//! Wizard commit endpoint: finalize a session into the vault and manifest.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use axum::http::HeaderMap;
use serde_json::{Value, json};

use super::{init_identity_available, init_identity_error};
use crate::audit::{AuditEvent, AuditKind};
use crate::clock::now_unix;
use crate::web::{ApiError, WebState, actor_header};

/// Removes in-memory secrets bound to a wizard session id.
async fn cleanup_session_secrets(state: &WebState, id: &str) {
    state.totp_seeds.lock().await.remove(id);
    state.admin_secrets.lock().await.remove(id);
}

pub(crate) async fn commit(
    State(state): State<Arc<WebState>>,
    RoutePath(id): RoutePath<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    // Clone the engine under the session lock so a failed identity load or
    // commit leaves the live session in place for retry. commit_session
    // deletes the journal only after all artifacts are written, so retrying
    // the same engine is safe.
    let engine = {
        let mut guard = state.wizards.lock().await;
        guard
            .get_mut(&id, now_unix())
            .ok_or_else(|| ApiError::not_found(format!("wizard session '{id}' is not active")))?
            .clone()
    };
    let flow = engine.session().flow_label();
    let stack = engine
        .session()
        .add_stack_data()
        .and_then(|data| data.stack_name.clone());
    if flow == "init-node" && !init_identity_available(&state) {
        let engine =
            state.wizards.lock().await.remove(&id).ok_or_else(|| {
                ApiError::not_found(format!("wizard session '{id}' is not active"))
            })?;
        let discard_result = engine.discard();
        cleanup_session_secrets(&state, &id).await;
        discard_result?;
        return Err(init_identity_error());
    }
    let identity = hl_secrets::load_identity(state.layout())
        .map_err(|error| ApiError::from(crate::error::DaemonError::Secrets(error)))?;
    let vault_guard = Arc::clone(&state.vault_lock).lock_owned().await;
    let report = tokio::task::spawn_blocking(move || {
        let _guard = vault_guard;
        engine.commit(&identity)
    })
    .await
    .map_err(|error| ApiError::from(crate::error::DaemonError::Task(error.to_string())))??;
    state.wizards.lock().await.remove(&id);
    cleanup_session_secrets(&state, &id).await;
    for warning in &report.warnings {
        tracing::warn!(warning = %warning, "wizard commit warning");
    }
    state.context.refresh_manifest().await;
    let actor = actor_header(&headers);
    let detail = format!(
        "wizard session '{id}' committed ({flow}, {} warning(s))",
        report.warnings.len()
    );
    if let Err(error) = state
        .context
        .audit()
        .append(&AuditEvent::new(AuditKind::WizardCommit, stack, detail).with_actor(&actor))
    {
        tracing::error!(%error, "failed to record wizard commit audit event");
    }
    Ok(Json(json!({
        "session_id": id,
        "committed": true,
        "warnings": report.warnings,
    })))
}
