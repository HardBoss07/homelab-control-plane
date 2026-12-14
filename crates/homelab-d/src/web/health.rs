//! Unauthenticated daemon readiness probe for the private console listener.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use super::WebState;

pub(super) async fn get(State(state): State<Arc<WebState>>) -> Response {
    let manifest = state.context.manifest_snapshot().await;
    let state_ready = crate::state::DaemonState::load(state.layout()).is_ok();
    let manifest_ready = !manifest.node.name.trim().is_empty();
    if !manifest_ready || !state_ready {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({
                "status": "unavailable",
                "manifest": manifest_ready,
                "state": state_ready,
            })),
        )
            .into_response();
    }
    (
        StatusCode::OK,
        Json(json!({
            "status": "ok",
            "node": manifest.node.name,
            "stacks": manifest.stacks.len(),
            "manifest": true,
            "state": true,
        })),
    )
        .into_response()
}
