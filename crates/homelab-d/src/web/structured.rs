//! Converts non-JSON extractor rejections into structured API error bodies.
//!
//! Axum `Query` and `Json` rejections answer with plain text, which the
//! console cannot map to a field. This middleware re-wraps every non-JSON
//! error response through `ApiError`, so rejections carry the same
//! `{ "error", "code", "field", "title", "detail", "remediation" }`
//! schema as handler errors, including the per-code title and remediation
//! defaults and the secret redaction applied to `detail`.

use axum::extract::Request;
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use super::api_error::{ApiError, status_code};

/// Upper bound for buffering one rejection body before re-wrapping it.
const MAX_REJECTION_BYTES: usize = 64 * 1024;

/// Rewrites plain-text 4xx/5xx responses into structured JSON error bodies.
pub async fn structured_errors(request: Request, next: Next) -> Response {
    let response = next.run(request).await;
    if response.status().is_success() {
        return response;
    }
    if is_json(response.headers()) {
        return response;
    }
    let (parts, body) = response.into_parts();
    let bytes = match axum::body::to_bytes(body, MAX_REJECTION_BYTES).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return ApiError::structured(
                parts.status,
                "error",
                None,
                "the server returned an unreadable error body",
            )
            .into_response();
        }
    };
    let text = String::from_utf8_lossy(&bytes);
    let trimmed = text.trim();
    let message = if trimmed.is_empty() {
        default_message(parts.status).to_owned()
    } else {
        trimmed.to_owned()
    };
    ApiError::structured(parts.status, status_code(parts.status), None, message).into_response()
}

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .trim()
                .to_ascii_lowercase()
                .starts_with("application/json")
        })
}

/// Fallback message when the rejection body is empty.
fn default_message(status: StatusCode) -> &'static str {
    match status.as_u16() {
        400 => "the request was rejected by an extractor; check the query parameters and body",
        413 => "the request body exceeds the accepted size",
        _ => "the request was rejected",
    }
}
