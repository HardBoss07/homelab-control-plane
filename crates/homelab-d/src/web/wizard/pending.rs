//! Listing, resuming, and discarding wizard transactions interrupted by a
//! daemon restart.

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
/// can offer Resume or Discard, mirroring the `hl-cli` startup scan. The
/// journal scan also returns the session the operator is running right now,
/// so the in-memory map supplies the `active` marker.
pub(crate) async fn pending(State(state): State<Arc<WebState>>) -> Result<Json<Value>, ApiError> {
    let now = now_unix();
    let active_ids = {
        let mut guard = state.wizards.lock().await;
        guard.active_ids(now)
    };
    let pending = list_pending(state.layout(), now, active_ids).await?;
    let entries: Vec<Value> = pending
        .iter()
        .map(|entry| {
            json!({
                "id": entry.session.id,
                "created_at": entry.session.created_at,
                "next_step": entry.session.next_step,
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
    let now = now_unix();
    let active_ids = state.wizards.lock().await.active_ids(now);
    let pending = list_pending(state.layout(), now, active_ids).await?;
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

/// Request body for discarding an interrupted wizard transaction.
#[derive(Debug, Deserialize)]
pub struct DiscardRequest {
    id: String,
}

/// Discards the journal of an interrupted transaction so the console can
/// clear a stale session, mirroring the `hl-cli` Discard option. Active
/// sessions keep their journal until abort or commit and must go through
/// `POST /api/wizard/{id}/discard` instead.
pub(crate) async fn discard_pending(
    State(state): State<Arc<WebState>>,
    Json(body): Json<DiscardRequest>,
) -> Result<Json<Value>, ApiError> {
    let id = body.id.trim().to_owned();
    if !is_safe_session_id(&id) {
        return Err(ApiError::validation(
            "id",
            "session ids contain only letters, digits, dashes, and underscores",
        ));
    }
    // Fail fast on a live session: discarding its journal out from under
    // the running engine would strand the operator mid-flow.
    if state.wizards.lock().await.contains(&id, now_unix()) {
        return Err(ApiError::conflict(
            "wizard_session_active",
            format!("wizard session '{id}' is active; abort it instead of discarding"),
        ));
    }
    let now = now_unix();
    let active_ids = state.wizards.lock().await.active_ids(now);
    let pending = list_pending(state.layout(), now, active_ids).await?;
    let entry = pending
        .iter()
        .find(|entry| entry.session.id == id)
        .ok_or_else(|| ApiError::not_found(format!("wizard session '{id}' is not pending")))?;
    // Only the journal path discovered by the scan is ever deleted, and the
    // id must equal the session parsed from that file, so a crafted id
    // cannot reach outside the transactions directory.
    let path = entry.path.clone();
    tokio::task::spawn_blocking(move || hl_wizard::journal::discard_transaction(&path))
        .await
        .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?
        .map_err(ApiError::from)?;
    Ok(Json(json!({ "session_id": id, "discarded": true })))
}

/// Rejects ids that could escape the transactions directory. Real ids are
/// `web-<32 lowercase hex>`; the whitelist is defense in depth because
/// deletion always uses a journal-discovered path.
fn is_safe_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '-' || character == '_'
        })
}

/// Prunes expired journals and reads the remaining ones without blocking the runtime.
async fn list_pending(
    layout: &PathLayout,
    now: u64,
    active_ids: Vec<String>,
) -> Result<Vec<PendingTransaction>, ApiError> {
    let layout = layout.clone();
    let active: std::collections::BTreeSet<String> = active_ids.into_iter().collect();
    tokio::task::spawn_blocking(move || {
        hl_wizard::journal::prune_expired_transactions_except(&layout, now, &active)?;
        hl_wizard::journal::list_pending_transactions(&layout)
    })
    .await
    .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?
    .map_err(ApiError::from)
}
