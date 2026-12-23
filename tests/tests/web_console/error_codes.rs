//! Shared status-to-code mapping for ApiError and structured rejections.

use anyhow::Result;
use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware;
use axum::routing::get;
use serde_json::Value;
use tower::ServiceExt;

async fn payload_too_large() -> StatusCode {
    StatusCode::PAYLOAD_TOO_LARGE
}

async fn unsupported_media_type() -> StatusCode {
    StatusCode::UNSUPPORTED_MEDIA_TYPE
}

fn structured_app() -> Router {
    Router::new()
        .route("/only-get", get(|| async { StatusCode::OK }))
        .route("/payload", get(payload_too_large))
        .route("/media", get(unsupported_media_type))
        .layer(middleware::from_fn(homelab_d::web::structured_errors))
}

async fn send(app: &Router, method: &str, uri: &str) -> Result<(StatusCode, Value)> {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())?;
    let response = app.clone().oneshot(request).await?;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
    let body: Value = serde_json::from_slice(&bytes)?;
    Ok((status, body))
}

#[tokio::test]
async fn structured_rejections_use_shared_codes_for_405_413_415() -> Result<()> {
    let app = structured_app();

    let (status, body) = send(&app, "POST", "/only-get").await?;
    assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(body["code"], "method_not_allowed");
    assert_eq!(body["field"], Value::Null);

    let (status, body) = send(&app, "GET", "/payload").await?;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["code"], "payload_too_large");

    let (status, body) = send(&app, "GET", "/media").await?;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(body["code"], "unsupported_media_type");
    Ok(())
}
