//! Unauthenticated daemon readiness probe for the private console listener.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::extract::connect_info::ConnectInfo;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde_json::json;

use super::WebState;

/// Builds a loopback-only readiness router for the activation probe.
pub fn loopback_router(state: Arc<WebState>) -> Router {
    Router::new()
        .route("/healthz", get(handle))
        .with_state(state)
}

pub(super) async fn handle(
    State(state): State<Arc<WebState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> Response {
    if !peer.ip().is_loopback() {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({ "status": "forbidden", "reason": "healthz is loopback-only" })),
        )
            .into_response();
    }

    let manifest = state.context.manifest_snapshot().await;
    let state_ready = crate::state::DaemonState::load(state.layout()).is_ok();
    let manifest_ready = !manifest.node.name.trim().is_empty();
    // Additive field: auth persistence freshness. lagging flips true while the
    // persisted web-auth.json revision trails memory or the last write failed,
    // and clears automatically once persistence catches up.
    let auth_persistence = state.auth_failures.persistence_status().await;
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
            "auth_persistence": {
                "lagging": auth_persistence.lagging,
                "last_write_failed": auth_persistence.last_write_failed,
                "current_revision": auth_persistence.current_revision,
                "persisted_revision": auth_persistence.persisted_revision,
            },
        })),
    )
        .into_response()
}
