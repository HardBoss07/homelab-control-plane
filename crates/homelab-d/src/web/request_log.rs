//! Structured HTTP request logging for non-2xx responses and client aborts.
//!
//! Logs never include request headers, bodies, query strings, or secrets.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use axum::extract::{MatchedPath, Request};
use axum::http::{Method, StatusCode};
use axum::middleware::Next;
use axum::response::Response;

static SERVER_SHUTTING_DOWN: AtomicBool = AtomicBool::new(false);

/// Marks in-flight requests as cancelled by server shutdown rather than by a
/// disconnected client. Called by the daemon after its run loop exits.
pub fn mark_shutting_down() {
    SERVER_SHUTTING_DOWN.store(true, Ordering::Release);
}

/// Returns true once server shutdown has been signalled.
#[must_use]
pub fn is_shutting_down() -> bool {
    SERVER_SHUTTING_DOWN.load(Ordering::Acquire)
}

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
        let shutting_down = is_shutting_down();
        let category = if shutting_down {
            "server_shutdown"
        } else {
            "client_aborted"
        };
        let message = if shutting_down {
            "request cancelled by server shutdown"
        } else if self.path == "/api/apply" {
            "apply request aborted by client"
        } else {
            "http request aborted by client"
        };
        tracing::warn!(
            method = %self.method,
            path = %self.path,
            duration_ms,
            error_category = %category,
            "{message}"
        );
    }
}

/// Returns the matched route template when available, otherwise a static
/// placeholder so unmatched paths cannot leak tokens into the log.
fn request_path(request: &Request) -> String {
    if let Some(matched) = request.extensions().get::<MatchedPath>() {
        return matched.as_str().to_owned();
    }
    "<unmatched>".to_owned()
}

fn elapsed_ms(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn error_category(status: StatusCode) -> &'static str {
    let code = status.as_u16();
    match code {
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
        _ if (400..=499).contains(&code) => "client_error",
        500..=599 => "server_error",
        _ => "non_success",
    }
}
