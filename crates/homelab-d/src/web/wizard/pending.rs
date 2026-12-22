//! Listing and resuming wizard transactions interrupted by a daemon restart.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use hl_core::PathLayout;
use hl_wizard::WizardEngine;
use hl_wizard::journal::PendingTransaction;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, WebState, describe};
use crate::clock::now_unix;
use crate::error::DaemonError;

/// Request body for resuming an interrupted wizard transaction.
#[derive(Debug, Deserialize)]
pub struct ResumeRequest {
    id: String,
}

/// Lists wizard transactions interrupted by a daemon restart so the console
/// can offer Resume or Discard, mirroring the `hl-cli` startup scan.
pub(crate) async fn pending(State(state): State<Arc<WebState>>) -> Result<Json<Value>, ApiError> {
    let pending = list_pending(state.layout()).await?;
    let entries: Vec<Value> = pending
        .iter()
        .map(|entry| {
            json!({
                "id": entry.session.id,
                "created_at": entry.session.created_at,
                "next_step": entry.session.next_step,
                "flow": entry.session.flow_label(),
            })
        })
        .collect();
    Ok(Json(json!({ "pending": entries })))
}

/// Loads one pending transaction back into the in-memory session map.
pub(crate) async fn resume(
    State(state): State<Arc<WebState>>,
    Json(body): Json<ResumeRequest>,
) -> Result<Json<Value>, ApiError> {
    let id = body.id.trim().to_owned();
    if id.is_empty() {
        return Err(ApiError::validation("id", "a session id is required"));
    }
    // Fail fast when the id is already live in memory. Scanning the journal
    // directory and loading an engine first would let `describe` mint a
    // pending TOTP seed for a session that can never be resumed. The
    // locked contains-plus-insert below stays as defense in depth against
    // a concurrent resume that lands in between.
    if state.wizards.lock().await.contains(&id, now_unix()) {
        return Err(ApiError::conflict(
            "wizard_session_active",
            format!("wizard session '{id}' is already active"),
        ));
    }
    let pending = list_pending(state.layout()).await?;
    let entry = pending
        .iter()
        .find(|entry| entry.session.id == id)
        .ok_or_else(|| ApiError::not_found(format!("wizard session '{id}' is not pending")))?;
    let path = entry.path.clone();
    let layout = state.layout().clone();
    let mut engine = tokio::task::spawn_blocking(move || WizardEngine::resume(layout, &path))
        .await
        .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?
        .map_err(ApiError::from)?;
    let created_at = engine.session().created_at;
    let value = describe(&state, &id, &mut engine, false).await?;
    let outcome = {
        let mut guard = state.wizards.lock().await;
        if guard.contains(&id, now_unix()) {
            Err(ApiError::conflict(
                "wizard_session_active",
                format!("wizard session '{id}' is already active"),
            ))
        } else if guard.insert(id, engine, created_at).is_err() {
            Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "too many active wizard sessions; finish or abort one first",
            ))
        } else {
            Ok(())
        }
    };
    outcome?;
    Ok(Json(value))
}

/// Reads the pending-transaction journal without blocking the runtime.
async fn list_pending(layout: &PathLayout) -> Result<Vec<PendingTransaction>, ApiError> {
    let layout = layout.clone();
    tokio::task::spawn_blocking(move || hl_wizard::journal::list_pending_transactions(&layout))
        .await
        .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?
        .map_err(ApiError::from)
}
