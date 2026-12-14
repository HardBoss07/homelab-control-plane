//! Console router with a public readiness probe and bearer-guarded API.

use std::sync::Arc;

use axum::Router;
use axum::middleware;
use axum::routing::{get, post};

use super::{
    WebState, authorize, health, journal, logs, os_updates, restore, rollback, routes, status,
    update, wizard,
};

pub fn build(state: Arc<WebState>) -> Router {
    let api = Router::new()
        .route("/api/wizard", post(wizard::start))
        .route("/api/wizard/{id}", get(wizard::inspect_session))
        .route("/api/wizard/{flow}/step", post(wizard::submit))
        .route("/api/wizard/{id}/commit", post(wizard::commit))
        .route("/api/wizard/{id}/abort", post(wizard::abort))
        .route("/api/routes", get(routes::list))
        .route("/api/logs", get(logs::snapshot))
        .route("/api/logs/stream", get(logs::stream))
        .route("/api/journal", get(journal::list))
        .route("/api/os-updates", get(os_updates))
        .route("/api/status", get(status::get))
        .route("/api/snapshots/{stack}", get(restore::snapshots))
        .route("/api/restore/{stack}", post(restore::apply))
        .route("/api/rollback/{stack}", post(rollback::apply))
        .route("/api/update/{stack}", post(update::apply))
        .layer(middleware::from_fn_with_state(state.clone(), authorize));

    Router::new()
        .route("/healthz", get(health::handle))
        .merge(api)
        .with_state(state)
        .merge(hl_web::router())
}
