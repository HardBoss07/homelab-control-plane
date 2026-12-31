//! Structured JSON error body shared by every console endpoint.
//!
//! Every 4xx/5xx response carries the stable schema
//! `{ "error", "code", "field", "title", "detail", "remediation" }`.
//! `error`, `code`, and `field` keep their exact original values so the
//! console tests and UI keep working; `title`, `detail`, and `remediation`
//! are additive fields derived from the stable code. Both message fields
//! use the same redaction helper, and every 5xx response emits one
//! redacted server-side error log.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use super::request_log;
use guidance::guidance;
use redaction::redact_sensitive;

mod guidance;
mod mapping;
mod redaction;

/// Error body returned to the console with a stable JSON shape:
/// `{ "error", "code", "field", "title", "detail", "remediation" }`.
pub(crate) struct ApiError {
    status: StatusCode,
    code: &'static str,
    field: Option<&'static str>,
    message: String,
    title: &'static str,
    remediation: &'static str,
}

impl ApiError {
    pub(crate) fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self::build(status, status_code(status), None, message)
    }

    pub(crate) fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, message)
    }

    pub(crate) fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }

    /// Returns the raw handler message without guidance decoration.
    pub(crate) fn message(&self) -> &str {
        &self.message
    }

    /// Returns the handler message with secret-bearing tokens redacted.
    pub(crate) fn redacted_message(&self) -> String {
        redact_sensitive(&self.message)
    }

    /// Appends operator recovery detail to the error message.
    pub(crate) fn append_message(mut self, suffix: &str) -> Self {
        self.message.push_str(suffix);
        self
    }

    pub(crate) fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, message)
    }

    /// A 400 rejection naming the one request field that failed validation.
    pub(crate) fn validation(field: &'static str, message: impl Into<String>) -> Self {
        Self::build(
            StatusCode::BAD_REQUEST,
            "validation_failed",
            Some(field),
            message,
        )
    }

    /// A 409 rejection for state that conflicts with the request, such as a
    /// secret key that already exists.
    pub(crate) fn conflict(code: &'static str, message: impl Into<String>) -> Self {
        Self::build(StatusCode::CONFLICT, code, None, message)
    }

    /// Builds an error with an explicit status, stable code, and optional field.
    pub(crate) fn structured(
        status: StatusCode,
        code: &'static str,
        field: Option<&'static str>,
        message: impl Into<String>,
    ) -> Self {
        Self::build(status, code, field, message)
    }

    /// Fills the title and remediation defaults from the stable code.
    fn build(
        status: StatusCode,
        code: &'static str,
        field: Option<&'static str>,
        message: impl Into<String>,
    ) -> Self {
        let (title, remediation) = guidance(code, status);
        Self {
            status,
            code,
            field,
            message: message.into(),
            title,
            remediation,
        }
    }
}

/// Maps an HTTP status to the stable error code the console expects.
pub(super) fn status_code(status: StatusCode) -> &'static str {
    match status.as_u16() {
        400 => "invalid_request",
        401 => "unauthorized",
        403 => "forbidden",
        404 => "not_found",
        405 => "method_not_allowed",
        409 => "conflict",
        413 => "payload_too_large",
        415 => "unsupported_media_type",
        429 => "rate_limited",
        code if code >= 500 => "internal",
        _ => "error",
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let message = redact_sensitive(&self.message);
        if self.status.is_server_error() {
            log_server_error(self.status, self.code, &message);
        }
        (
            self.status,
            Json(json!({
                "error": &message,
                "code": self.code,
                "field": self.field,
                "title": self.title,
                "detail": &message,
                "remediation": self.remediation,
            })),
        )
            .into_response()
    }
}

/// Emits one structured server-side error event for a 5xx response. The
/// message is already redacted so secret material never reaches journald.
fn log_server_error(status: StatusCode, error_code: &'static str, message: &str) {
    if let Some(request_id) = request_log::current_request_id() {
        tracing::error!(
            status = status.as_u16(),
            error_code = %error_code,
            request_id = %request_id,
            message = %message,
            "api error response"
        );
    } else {
        tracing::error!(
            status = status.as_u16(),
            error_code = %error_code,
            message = %message,
            "api error response"
        );
    }
}

/// Test-only hook exposing one structured error response for mapping and
/// redaction assertions from the centralized integration tests.
#[doc(hidden)]
pub fn test_api_error_response(
    status: StatusCode,
    code: &'static str,
    message: impl Into<String>,
) -> Response {
    ApiError::structured(status, code, None, message).into_response()
}

/// Test-only hook mapping one backup error through the real API conversion.
#[doc(hidden)]
pub fn test_backup_error_response(error: hl_backup::BackupError) -> Response {
    ApiError::from(error).into_response()
}

/// Test-only hook mapping one wizard error through the real API conversion.
#[doc(hidden)]
pub fn test_wizard_error_response(error: hl_wizard::WizardError) -> Response {
    ApiError::from(error).into_response()
}
