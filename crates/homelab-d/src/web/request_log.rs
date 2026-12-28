//! Structured HTTP request logging for non-2xx responses and client aborts.
//!
//! Logs never include request headers, bodies, query strings, or secrets.

use std::time::Instant;

use axum::extract::{MatchedPath, Request};
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::Response;

/// Logs non-2xx API responses and requests cancelled before completion.
pub async fn log_http_requests(request: Request, next: Next) -> Response {
    let started = Instant::now();
    let method = request.method().clone();
    let path = request_path(&request);
    let mut guard = AbortGuard {
        method: method.clone(),
        path: path.clone(),
        started,
        completed: false,
    };

    let response = next.run(request).await;
    guard.completed = true;
    let status = response.status();
    if !status.is_success() {
        let duration_ms = elapsed_ms(started);
        let category = error_category(status);
        if status.is_server_error() {
            tracing::error!(
                method = %method,
                path = %path,
                status = status.as_u16(),
                duration_ms,
                error_category = %category,
                "http request failed"
            );
        } else {
            tracing::warn!(
                method = %method,
                path = %path,
                status = status.as_u16(),
                duration_ms,
                error_category = %category,
                "http request failed"
            );
        }
    }
    response
}

/// Emits one log line when the request future is dropped before completion.
struct AbortGuard {
    method: Method,
    path: String,
    started: Instant,
    completed: bool,
}

impl Drop for AbortGuard {
    fn drop(&mut self) {
        if self.completed {
            return;
        }
        let duration_ms = elapsed_ms(self.started);
        if self.path == "/api/apply" {
            tracing::warn!(
                method = %self.method,
                path = %self.path,
                duration_ms,
                error_category = %"client_aborted",
                "apply request aborted by client"
            );
        } else {
            tracing::warn!(
                method = %self.method,
                path = %self.path,
                duration_ms,
                error_category = %"client_aborted",
                "http request aborted by client"
            );
        }
    }
}

/// Returns the matched route template when available, otherwise the raw path.
/// Both forms exclude the query string.
fn request_path(request: &Request) -> String {
    if let Some(matched) = request.extensions().get::<MatchedPath>() {
        return matched.as_str().to_owned();
    }
    request.uri().path().to_owned()
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn error_category(status: StatusCode) -> &'static str {
    match status.as_u16() {
        300..=399 => "redirect",
        400 => "bad_request",
        401 => "unauthorized",
        403 => "forbidden",
        404 => "not_found",
        405 => "method_not_allowed",
        409 => "conflict",
        413 => "payload_too_large",
        415 => "unsupported_media_type",
        429 => "rate_limited",
        400..=499 => "client_error",
        500..=599 => "server_error",
        _ => "non_success",
    }
}
