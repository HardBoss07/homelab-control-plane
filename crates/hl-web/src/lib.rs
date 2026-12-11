//! Self-contained operator web console assets served over the Tailscale listener.

use axum::Router;
use axum::response::Html;
use axum::routing::get;

/// Embedded single-page console. It has no external asset or build dependency.
pub const INDEX_HTML: &str = include_str!("ui/index.html");

/// Builds the static asset router. Data endpoints live in `homelab-d`.
pub fn router() -> Router {
    Router::new()
        .route("/", get(index))
        .route("/index.html", get(index))
}

async fn index() -> Html<&'static str> {
    Html(INDEX_HTML)
}
