//! HTTP request logging: non-2xx responses and aborted apply requests.

use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::middleware;
use axum::routing::{get, post};
use tower::ServiceExt;
use tracing_subscriber::fmt::MakeWriter;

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

async fn fail_not_found() -> StatusCode {
    StatusCode::NOT_FOUND
}

async fn fail_server() -> StatusCode {
    StatusCode::INTERNAL_SERVER_ERROR
}

async fn hang_forever() -> StatusCode {
    std::future::pending().await
}

fn app() -> Router {
    Router::new()
        .route("/api/items/{id}", post(fail_not_found))
        .route("/api/broken", get(fail_server))
        .route("/api/apply", post(hang_forever))
        .layer(middleware::from_fn(homelab_d::web::log_http_requests))
}

#[tokio::test(flavor = "current_thread")]
async fn non_2xx_responses_log_route_without_request_secrets() -> Result<()> {
    let capture = Capture::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(capture.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::TRACE)
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let request = Request::builder()
        .method("POST")
        .uri("/api/items/private-item?token=query-secret-value")
        .header("authorization", "Bearer auth-secret-value")
        .header("cookie", "session=cookie-secret-value")
        .header("content-type", "application/json")
        .body(Body::from(r#"{"totp":"body-secret-value"}"#))?;
    let response = app().oneshot(request).await?;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);

    let request = Request::builder()
        .method("GET")
        .uri("/api/broken")
        .body(Body::empty())?;
    let response = app().oneshot(request).await?;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);

    let logs = capture.text();
    assert!(logs.contains("method=POST"), "{logs}");
    assert!(logs.contains("path=/api/items/{id}"), "{logs}");
    assert!(logs.contains("status=404"), "{logs}");
    assert!(logs.contains("error_category=not_found"), "{logs}");
    assert!(logs.contains("duration_ms="), "{logs}");
    assert!(logs.contains("http request failed"), "{logs}");
    assert!(logs.contains("method=GET"), "{logs}");
    assert!(logs.contains("path=/api/broken"), "{logs}");
    assert!(logs.contains("status=500"), "{logs}");
    assert!(logs.contains("error_category=server_error"), "{logs}");
    for secret in [
        "auth-secret-value",
        "cookie-secret-value",
        "query-secret-value",
        "body-secret-value",
        "private-item",
        "Bearer",
    ] {
        assert!(!logs.contains(secret), "log leaked {secret}: {logs}");
    }
    Ok(())
}

#[tokio::test(flavor = "current_thread")]
async fn aborted_apply_request_logs_client_abort() -> Result<()> {
    let capture = Capture::default();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(capture.clone())
        .with_ansi(false)
        .with_max_level(tracing::Level::TRACE)
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let request = Request::builder()
        .method("POST")
        .uri("/api/apply")
        .header("authorization", "Bearer apply-secret-value")
        .body(Body::from(r#"{"totp":"apply-totp-secret"}"#))?;
    let result = tokio::time::timeout(Duration::from_millis(20), app().oneshot(request)).await;
    assert!(result.is_err(), "apply handler should still be pending");

    let logs = capture.text();
    assert!(logs.contains("apply request aborted by client"), "{logs}");
    assert!(logs.contains("method=POST"), "{logs}");
    assert!(logs.contains("path=/api/apply"), "{logs}");
    assert!(logs.contains("error_category=client_aborted"), "{logs}");
    assert!(!logs.contains("apply-secret-value"), "{logs}");
    assert!(!logs.contains("apply-totp-secret"), "{logs}");
    Ok(())
}
