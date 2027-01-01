//! Server-side 5xx logging and request correlation for structured API errors.

use std::io;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::middleware;
use axum::response::Response;
use axum::routing::get;
use tower::ServiceExt;
use tracing_subscriber::fmt::MakeWriter;

const AGE_SECRET: &str = "AGE-SECRET-KEY-1QYQSZQGPQYQSZQGPQYQSZQGPQYQSZQGPQYQSZQGPQYQSZQGPQYQSZQG";
const BASE64_SECRET: &str = "dG9wLXNlY3JldC10b2tlbi12YWx1ZS0xMjM0NTY3ODkw";

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

struct CaptureWriter(Arc<Mutex<Vec<u8>>>);

impl<'a> MakeWriter<'a> for Capture {
    type Writer = CaptureWriter;

    fn make_writer(&'a self) -> Self::Writer {
        CaptureWriter(Arc::clone(&self.0))
    }
}

impl io::Write for CaptureWriter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Ok(mut buffer) = self.0.lock() {
            buffer.extend_from_slice(bytes);
        }
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Capture {
    fn text(&self) -> String {
        self.0
            .lock()
            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
            .unwrap_or_default()
    }
}

#[tokio::test]
async fn server_error_logs_redacted_detail_and_client_error_stays_quiet() -> Result<()> {
    let capture = Capture::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(capture.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::TRACE)
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let client_response = homelab_d::web::test_api_error_response(
        StatusCode::BAD_REQUEST,
        "invalid_request",
        format!("bad input {AGE_SECRET}"),
    );
    assert_eq!(client_response.status(), StatusCode::BAD_REQUEST);
    assert!(
        !capture.text().contains("ERROR"),
        "4xx must not emit an ERROR log: {}",
        capture.text()
    );

    let response = homelab_d::web::test_api_error_response(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        format!("backup failed with {AGE_SECRET}"),
    );
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let logs = capture.text();
    assert!(logs.contains("ERROR"), "{logs}");
    assert!(logs.contains("status=500"), "{logs}");
    assert!(logs.contains("error_code=internal"), "{logs}");
    assert!(logs.contains("<redacted>"), "{logs}");
    assert!(!logs.contains(AGE_SECRET), "log leaked secret: {logs}");
    Ok(())
}

#[tokio::test]
async fn server_error_log_carries_request_id_header_and_log_field() -> Result<()> {
    let capture = Capture::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(capture.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::TRACE)
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    async fn fail() -> Response {
        homelab_d::web::test_api_error_response(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            format!("boom {BASE64_SECRET}"),
        )
    }
    let app = Router::new()
        .route("/api/fail", get(fail))
        .layer(middleware::from_fn(homelab_d::web::log_http_requests));
    let request = Request::builder().uri("/api/fail").body(Body::empty())?;
    let response = app.oneshot(request).await?;
    let request_id = response
        .headers()
        .get("x-request-id")
        .and_then(|value| value.to_str().ok())
        .context("x-request-id header missing")?
        .to_owned();
    assert!(!request_id.is_empty());
    let logs = capture.text();
    assert!(
        logs.contains(&format!("request_id={request_id}")),
        "error log must carry request id {request_id}: {logs}"
    );
    assert!(logs.contains("error_code=internal"), "{logs}");
    assert!(!logs.contains(BASE64_SECRET), "log leaked secret: {logs}");
    Ok(())
}
