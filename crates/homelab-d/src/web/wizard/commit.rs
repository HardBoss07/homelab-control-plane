//! Wizard commit endpoint: finalize a session into the vault and manifest.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use serde_json::{Value, json};

use super::{init_identity_available, init_identity_error};
use crate::web::{ApiError, WebState};

pub(crate) async fn commit(
    State(state): State<Arc<WebState>>,
    RoutePath(id): RoutePath<String>,
) -> Result<Json<Value>, ApiError> {
    let engine = state
        .wizards
        .lock()
        .await
        .remove(&id)
        .ok_or_else(|| ApiError::not_found(format!("wizard session '{id}' is not active")))?;
    if engine.session().flow_label() == "init" && !init_identity_available(&state) {
        engine.discard()?;
        return Err(init_identity_error());
    }
    let identity = hl_secrets::load_identity(state.layout())
        .map_err(|error| ApiError::from(crate::error::DaemonError::Secrets(error)))?;
    let vault_guard = state.vault_lock.lock().await;
    let report = tokio::task::spawn_blocking(move || engine.commit(&identity))
        .await
        .map_err(|error| ApiError::from(crate::error::DaemonError::Task(error.to_string())))??;
    drop(vault_guard);
    for warning in &report.warnings {
        tracing::warn!(warning = %warning, "wizard commit warning");
    }
    state.totp_seeds.lock().await.remove(&id);
    state.admin_secrets.lock().await.remove(&id);
    Ok(Json(json!({
        "session_id": id,
        "committed": true,
        "warnings": report.warnings,
    })))
}
