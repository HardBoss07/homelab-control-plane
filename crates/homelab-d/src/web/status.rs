//! Daemon maintenance status: reconcile, backup, and integrity check timestamps.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use serde_json::{Value, json};

use super::WebState;

pub(super) async fn get(State(state): State<Arc<WebState>>) -> Json<Value> {
    let snapshot = state.context.state_snapshot().await;
    Json(json!({
        "last_reconcile": snapshot.last_reconcile,
        "last_backup": snapshot.last_backup,
        "last_verify": snapshot.last_verify,
        "verified_snapshots": snapshot.verified_snapshots,
        "backup_interval_secs": state.context.backup_interval().as_secs(),
    }))
}
