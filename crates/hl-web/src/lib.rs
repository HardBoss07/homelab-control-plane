//! Self-contained operator web console assets served over the Tailscale listener.

use axum::Router;
use axum::http::header;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use hl_core::RANDOM_ID_BYTES;

/// Embedded console document. It has no build step and no external dependencies.
pub const INDEX_HTML: &str = include_str!("ui/index.html");
/// Console stylesheet.
pub const STYLES_CSS: &str = include_str!("ui/styles.css");
/// Shared helpers: token handling, API calls, toasts, and DOM builders.
pub const CORE_JS: &str = include_str!("ui/core.js");
/// Static wizard step data shared by the wizard panel.
pub const WIZARD_DATA_JS: &str = include_str!("ui/wizard-data.js");
/// Stack inventory, lifecycle actions, presets, and password generator.
pub const STACKS_JS: &str = include_str!("ui/stacks.js");
/// Secret key listing, write-only entry, and TOTP-gated rotation.
pub const SECRETS_JS: &str = include_str!("ui/secrets.js");
/// Doctor, plan, apply, and backup panels with formatted output.
pub const PANELS_JS: &str = include_str!("ui/panels.js");
/// Shared console helpers: time formatting, stack dropdowns, quick ranges.
pub const HELPERS_JS: &str = include_str!("ui/helpers.js");
/// Maintenance and OS status summary cards with quick actions.
pub const STATUS_JS: &str = include_str!("ui/status.js");
/// Readable route table with a collapsed raw config panel.
pub const ROUTES_JS: &str = include_str!("ui/routes.js");
/// Log snapshots and SSE streaming with time-window pickers.
pub const LOGS_JS: &str = include_str!("ui/logs.js");
/// Audit journal query with time-window pickers and stack dropdown.
pub const JOURNAL_JS: &str = include_str!("ui/journal.js");
/// Snapshot listing and TOTP-gated restore with confirmation.
pub const RESTORE_JS: &str = include_str!("ui/restore.js");
/// TOTP-gated rollback with confirmation dialog.
pub const ROLLBACK_JS: &str = include_str!("ui/rollback.js");
/// Console entry point that wires the panel modules together.
pub const APP_JS: &str = include_str!("ui/app.js");
/// Guided wizard form rendering and interrupted-session recovery.
pub const WIZARD_JS: &str = include_str!("ui/wizard.js");

/// Placeholder replaced with a per-response CSP nonce.
const NONCE_PLACEHOLDER: &str = "__CSP_NONCE__";

/// Builds the static asset router. Data endpoints live in `homelab-d`.
pub fn router() -> Router {
    Router::new()
        .route("/", get(index))
        .route("/index.html", get(index))
        .route("/styles.css", get(styles))
        .route("/core.js", get(core))
        .route("/wizard-data.js", get(wizard_data))
        .route("/stacks.js", get(stacks))
        .route("/secrets.js", get(secrets))
        .route("/panels.js", get(panels))
        .route("/helpers.js", get(helpers))
        .route("/status.js", get(status))
        .route("/routes.js", get(routes))
        .route("/logs.js", get(logs))
        .route("/journal.js", get(journal))
        .route("/restore.js", get(restore))
        .route("/rollback.js", get(rollback))
        .route("/app.js", get(app))
        .route("/wizard.js", get(wizard))
}

async fn index() -> Response {
    let nonce: [u8; RANDOM_ID_BYTES] = rand::random();
    let nonce = hex::encode(nonce);
    let html = INDEX_HTML.replace(NONCE_PLACEHOLDER, &nonce);
    let csp = format!(
        "default-src 'none'; style-src 'self' 'nonce-{nonce}'; \
         script-src 'self' 'nonce-{nonce}'; connect-src 'self'; img-src 'self' data:; \
         base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    );
    let mut response = Html(html).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_SECURITY_POLICY, header_value(&csp));
    secure_headers(headers);
    response
}

async fn styles() -> Response {
    asset(STYLES_CSS, "text/css; charset=utf-8")
}

async fn core() -> Response {
    asset(CORE_JS, "text/javascript; charset=utf-8")
}

async fn wizard_data() -> Response {
    asset(WIZARD_DATA_JS, "text/javascript; charset=utf-8")
}

async fn stacks() -> Response {
    asset(STACKS_JS, "text/javascript; charset=utf-8")
}

async fn secrets() -> Response {
    asset(SECRETS_JS, "text/javascript; charset=utf-8")
}

async fn panels() -> Response {
    asset(PANELS_JS, "text/javascript; charset=utf-8")
}

async fn helpers() -> Response {
    asset(HELPERS_JS, "text/javascript; charset=utf-8")
}

async fn status() -> Response {
    asset(STATUS_JS, "text/javascript; charset=utf-8")
}

async fn routes() -> Response {
    asset(ROUTES_JS, "text/javascript; charset=utf-8")
}

async fn logs() -> Response {
    asset(LOGS_JS, "text/javascript; charset=utf-8")
}

async fn journal() -> Response {
    asset(JOURNAL_JS, "text/javascript; charset=utf-8")
}

async fn restore() -> Response {
    asset(RESTORE_JS, "text/javascript; charset=utf-8")
}

async fn rollback() -> Response {
    asset(ROLLBACK_JS, "text/javascript; charset=utf-8")
}

async fn app() -> Response {
    asset(APP_JS, "text/javascript; charset=utf-8")
}

async fn wizard() -> Response {
    asset(WIZARD_JS, "text/javascript; charset=utf-8")
}

fn asset(body: &'static str, content_type: &'static str) -> Response {
    let mut response = ([(header::CONTENT_TYPE, content_type)], body).into_response();
    let headers = response.headers_mut();
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, header_value("nosniff"));
    headers.insert(header::CACHE_CONTROL, header_value("no-store"));
    response
}

fn secure_headers(headers: &mut header::HeaderMap) {
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, header_value("nosniff"));
    headers.insert(header::REFERRER_POLICY, header_value("no-referrer"));
    headers.insert(header::X_FRAME_OPTIONS, header_value("DENY"));
    headers.insert(header::CACHE_CONTROL, header_value("no-store"));
}

fn header_value(value: &str) -> axum::http::HeaderValue {
    axum::http::HeaderValue::from_str(value).unwrap_or_else(|_| {
        // CSP values are generated from hex and fixed text, so this is unreachable.
        axum::http::HeaderValue::from_static("default-src 'none'")
    })
}
