//! Structured JSON error body shared by every console endpoint.
//!
//! Every 4xx/5xx response carries the stable schema
//! `{ "error", "code", "field", "title", "detail", "remediation" }`.
//! `error`, `code`, and `field` keep their exact original values so the
//! console tests and UI keep working; `title`, `detail`, and `remediation`
//! are additive fields derived from the stable code.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::error::DaemonError;

mod guidance;

use guidance::{guidance, redact_opaque_ids};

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

impl From<DaemonError> for ApiError {
    fn from(error: DaemonError) -> Self {
        match error {
            DaemonError::UnknownStack(detail) => Self::structured(
                StatusCode::NOT_FOUND,
                "unknown_stack",
                Some("stack"),
                detail,
            ),
            DaemonError::Core(hl_core::CoreError::Validation(detail)) => {
                Self::structured(StatusCode::BAD_REQUEST, "validation_failed", None, detail)
            }
            DaemonError::Docker(error) => Self::from(error),
            DaemonError::Secrets(error) => Self::from(error),
            DaemonError::InvalidSignature => Self::structured(
                StatusCode::UNAUTHORIZED,
                "invalid_signature",
                None,
                error.to_string(),
            ),
            other => Self::new(StatusCode::INTERNAL_SERVER_ERROR, other.to_string()),
        }
    }
}

impl From<hl_ipc::StorageError> for ApiError {
    fn from(error: hl_ipc::StorageError) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
    }
}

impl From<hl_wizard::WizardError> for ApiError {
    fn from(error: hl_wizard::WizardError) -> Self {
        Self::bad_request(error.to_string())
    }
}

impl From<hl_secrets::SecretsError> for ApiError {
    fn from(error: hl_secrets::SecretsError) -> Self {
        match error {
            hl_secrets::SecretsError::MissingKey(detail) => {
                Self::structured(StatusCode::BAD_REQUEST, "missing_credential", None, detail)
            }
            other => Self::new(StatusCode::INTERNAL_SERVER_ERROR, other.to_string()),
        }
    }
}

impl From<hl_ingress::IngressError> for ApiError {
    fn from(error: hl_ingress::IngressError) -> Self {
        Self::bad_request(error.to_string())
    }
}

impl From<hl_core::CoreError> for ApiError {
    fn from(error: hl_core::CoreError) -> Self {
        match error {
            hl_core::CoreError::Validation(detail) => Self::validation("manifest", detail),
            other => Self::new(StatusCode::INTERNAL_SERVER_ERROR, other.to_string()),
        }
    }
}

impl From<hl_docker::DockerError> for ApiError {
    fn from(error: hl_docker::DockerError) -> Self {
        match error {
            hl_docker::DockerError::InvalidStack(detail) => Self::structured(
                StatusCode::BAD_REQUEST,
                "validation_failed",
                Some("stack"),
                detail,
            ),
            hl_docker::DockerError::BindMountRejected { raw_source, reason } => Self::structured(
                StatusCode::BAD_REQUEST,
                "validation_failed",
                Some("volumes"),
                format!("refusing bind mount source {raw_source}: {reason}"),
            ),
            other => Self::new(StatusCode::INTERNAL_SERVER_ERROR, other.to_string()),
        }
    }
}

impl From<hl_backup::BackupError> for ApiError {
    fn from(error: hl_backup::BackupError) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (
            self.status,
            Json(json!({
                "error": self.message,
                "code": self.code,
                "field": self.field,
                "title": self.title,
                "detail": redact_opaque_ids(&self.message),
                "remediation": self.remediation,
            })),
        )
            .into_response()
    }
}
