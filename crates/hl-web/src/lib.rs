//! Self-contained operator web console assets served over the Tailscale listener.

mod assets;
mod headers;

use axum::Router;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use hl_core::RANDOM_ID_BYTES;

pub use assets::{
    APP_JS, CORE_API_JS, CORE_DOM_JS, HELPERS_JS, INDEX_HTML, JOURNAL_JS, LOGS_JS, PANELS_JS,
    RESTORE_JS, ROLLBACK_JS, ROUTES_JS, SECRETS_JS, STACKS_JS, STATUS_CARDS_JS, STATUS_JS,
    STYLES_COMPONENTS_CSS, STYLES_CSS, STYLES_TOKENS_CSS, UI_HELPERS_JS, UI_POLISH_JS,
    WIZARD_COLLECT_JS, WIZARD_DATA_JS, WIZARD_FORM_JS, WIZARD_SESSION_JS,
};

const _: () = assert!(
    RANDOM_ID_BYTES >= 16,
    "CSP nonce requires at least 16 bytes (128 bits) of entropy"
);

/// Builds the static asset router. Data endpoints live in `homelab-d`.
pub fn router() -> Router {
    let mut router = Router::new()
        .route("/", get(index))
        .route("/index.html", get(index));

    for asset_def in assets::ASSETS {
        let etag = HeaderValue::from_bytes(&asset_def.etag).ok();
        router = router.route(
            asset_def.path,
            get(move |req_headers: HeaderMap| {
                let etag = etag.clone();
                async move { asset(asset_def.body, asset_def.content_type, etag, &req_headers) }
            }),
        );
    }
    router
}

async fn index() -> Response {
    let nonce: [u8; RANDOM_ID_BYTES] = rand::random();
    let nonce = hex::encode(nonce);
    let html = assets::INDEX_HTML.replace(assets::NONCE_PLACEHOLDER, &nonce);

    let Some(csp_header) = headers::csp_header(&nonce) else {
        let mut response = (
            StatusCode::INTERNAL_SERVER_ERROR,
            "failed to build Content-Security-Policy header",
        )
            .into_response();
        let res_headers = response.headers_mut();
        res_headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("default-src 'none'"),
        );
        headers::secure_headers(res_headers);
        return response;
    };

    let mut response = Html(html).into_response();
    let res_headers = response.headers_mut();
    res_headers.insert(header::CONTENT_SECURITY_POLICY, csp_header);
    headers::secure_headers(res_headers);
    response
}

fn asset(
    body: &'static str,
    content_type: &'static str,
    etag: Option<HeaderValue>,
    req_headers: &HeaderMap,
) -> Response {
    let not_modified = etag
        .as_ref()
        .and_then(|val| val.to_str().ok())
        .is_some_and(|tag| headers::etag_matches(req_headers, tag));

    if not_modified {
        let mut response = StatusCode::NOT_MODIFIED.into_response();
        headers::asset_headers(response.headers_mut(), etag);
        return response;
    }
    let mut response = ([(header::CONTENT_TYPE, content_type)], body).into_response();
    headers::asset_headers(response.headers_mut(), etag);
    response
}
