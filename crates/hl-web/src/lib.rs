//! Self-contained operator web console assets served over the Tailscale listener.

use axum::Router;
use axum::http::header;
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use hl_core::RANDOM_ID_BYTES;

/// Embedded single-page console. It has no external asset or build dependency.
pub const INDEX_HTML: &str = include_str!("ui/index.html");

/// Placeholder replaced with a per-response CSP nonce.
const NONCE_PLACEHOLDER: &str = "__CSP_NONCE__";

/// Builds the static asset router. Data endpoints live in `homelab-d`.
pub fn router() -> Router {
    Router::new()
        .route("/", get(index))
        .route("/index.html", get(index))
}

async fn index() -> Response {
    let nonce: [u8; RANDOM_ID_BYTES] = rand::random();
    let nonce = hex::encode(nonce);
    let html = INDEX_HTML.replace(NONCE_PLACEHOLDER, &nonce);
    let csp = format!(
        "default-src 'none'; style-src 'nonce-{nonce}'; script-src 'nonce-{nonce}'; \
         connect-src 'self'; img-src 'self' data:; base-uri 'none'; form-action 'none'; \
         frame-ancestors 'none'"
    );
    let mut response = Html(html).into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        header_value(&csp),
    );
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, header_value("nosniff"));
    headers.insert(header::REFERRER_POLICY, header_value("no-referrer"));
    headers.insert(header::X_FRAME_OPTIONS, header_value("DENY"));
    headers.insert(header::CACHE_CONTROL, header_value("no-store"));
    response
}

fn header_value(value: &str) -> axum::http::HeaderValue {
    axum::http::HeaderValue::from_str(value).unwrap_or_else(|_| {
        // CSP values are generated from hex and fixed text, so this is unreachable.
        axum::http::HeaderValue::from_static("default-src 'none'")
    })
}
