//! Console router with a public readiness probe and bearer-guarded API.

use std::sync::Arc;

use axum::Router;
use axum::middleware;
use axum::routing::{get, post};

use super::{
    WebState, apply, auth, backup, doctor, guard::authorize, health, journal, lifecycle, logs,
    os_updates, plan, presets, request_log, restore, rollback, routes, secrets, stacks, status,
    structured, update, wizard,
};

pub fn build(state: Arc<WebState>) -> Router {
    let api = Router::new()
        .route("/api/auth/session", get(auth::session))
        .route("/api/wizard", post(wizard::start))
        .route("/api/wizard/pending", get(wizard::pending))
        .route("/api/wizard/pending/discard", post(wizard::discard_pending))
        .route("/api/wizard/resume", post(wizard::resume))
        .route("/api/wizard/{id}", get(wizard::inspect_session))
        .route("/api/wizard/{flow}/step", post(wizard::submit))
        .route("/api/wizard/{id}/commit", post(wizard::commit))
        .route("/api/wizard/{id}/abort", post(wizard::abort))
        // Contract alias: discarding an active session is the abort flow.
        .route("/api/wizard/{id}/discard", post(wizard::abort))
        .route("/api/wizard/{id}/tunnels", get(wizard::tunnel_list))
        .route("/api/stacks", get(stacks::list))
        .route("/api/stacks/{stack}/remove", post(stacks::remove))
        .route("/api/presets", get(presets::list))
        .route("/api/presets/password", post(presets::generate))
        .route("/api/plan", get(plan::build))
        .route("/api/apply", post(apply::apply))
        .route("/api/apply/jobs/{job_id}/events", get(apply::job_events))
        .route("/api/doctor", get(doctor::run))
        .route("/api/secrets", get(secrets::list))
        .route("/api/secrets/set", post(secrets::set))
        .route("/api/secrets/rotate", post(secrets::rotate))
        .route("/api/backup", post(backup::run))
        .route("/api/stacks/{stack}/start", post(lifecycle::start))
        .route("/api/stacks/{stack}/stop", post(lifecycle::stop))
        .route("/api/stacks/{stack}/restart", post(lifecycle::restart))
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
        .layer(middleware::from_fn_with_state(state.clone(), authorize))
        .layer(middleware::from_fn(structured::structured_errors))
        .layer(middleware::from_fn(request_log::log_http_requests));

    // Login and logout manage the session cookie itself, so both must run
    // outside the `authorize` guard they are meant to satisfy. The CSRF
    // origin verdict inside both handlers keeps a cross site request from
    // planting or clearing a cookie in the victim's browser.
    let login = Router::new()
        .route("/api/auth/login", post(auth::login))
        .route("/api/auth/logout", post(auth::logout))
        .layer(middleware::from_fn(structured::structured_errors))
        .layer(middleware::from_fn(request_log::log_http_requests));

    Router::new()
        .route("/healthz", get(health::handle))
        .merge(login)
        .merge(api)
        .with_state(state)
        .merge(hl_web::router())
}
