//! Error conversions for the structured console API.

use axum::http::StatusCode;

use super::ApiError;
use crate::error::DaemonError;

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
            DaemonError::Backup(error) => Self::from(error),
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
        let message = error.to_string();
        match error {
            hl_wizard::WizardError::InvalidTransition(_)
            | hl_wizard::WizardError::IncompleteSession(_) => {
                Self::structured(StatusCode::CONFLICT, "conflict", None, message)
            }
            hl_wizard::WizardError::Validation(detail)
                if detail.starts_with("TOTP verification failed: invalid TOTP code") =>
            {
                Self::structured(StatusCode::BAD_REQUEST, "invalid_totp", None, message)
            }
            hl_wizard::WizardError::Validation(_)
            | hl_wizard::WizardError::MissingPrerequisite(_) => Self::bad_request(message),
            hl_wizard::WizardError::Io { .. } | hl_wizard::WizardError::JournalParse(_) => {
                Self::new(StatusCode::INTERNAL_SERVER_ERROR, message)
            }
            hl_wizard::WizardError::Core(error) => Self::from(error),
            hl_wizard::WizardError::Secrets(error) => Self::from(error),
            hl_wizard::WizardError::Inspect(error) => inspect_error(error),
        }
    }
}

fn inspect_error(error: hl_inspect::InspectError) -> ApiError {
    let message = error.to_string();
    match error {
        hl_inspect::InspectError::MissingFile(_)
        | hl_inspect::InspectError::UnsupportedSource(_)
        | hl_inspect::InspectError::InvalidPreset(_)
        | hl_inspect::InspectError::InvalidImageReference(_) => ApiError::bad_request(message),
        hl_inspect::InspectError::Core(error) => ApiError::from(error),
        hl_inspect::InspectError::ImageResolution(_)
        | hl_inspect::InspectError::Io { .. }
        | hl_inspect::InspectError::Yaml(_)
        | hl_inspect::InspectError::Toml(_) => {
            ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, message)
        }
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
        let message = error.to_string();
        match error {
            hl_ingress::IngressError::InvalidRoute { .. } => Self::bad_request(message),
            hl_ingress::IngressError::Core(error) => Self::from(error),
            hl_ingress::IngressError::Secrets(error) => Self::from(error),
            hl_ingress::IngressError::Io { .. }
            | hl_ingress::IngressError::Yaml(_)
            | hl_ingress::IngressError::Json(_)
            | hl_ingress::IngressError::Http(_)
            | hl_ingress::IngressError::Provider(_)
            | hl_ingress::IngressError::SyncFailed { .. } => {
                Self::new(StatusCode::INTERNAL_SERVER_ERROR, message)
            }
        }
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
        let message = error.to_string();
        match error {
            hl_backup::BackupError::CommandFailed { .. }
            | hl_backup::BackupError::PreHookFailed(_)
            | hl_backup::BackupError::SnapshotUnverified(_)
            | hl_backup::BackupError::Io { .. } => {
                Self::new(StatusCode::INTERNAL_SERVER_ERROR, message)
            }
            hl_backup::BackupError::MissingCredential(detail) => {
                Self::structured(StatusCode::BAD_REQUEST, "missing_credential", None, detail)
            }
            hl_backup::BackupError::DuplicateEnvKey { .. }
            | hl_backup::BackupError::BackupBusy { .. } => {
                Self::structured(StatusCode::CONFLICT, "conflict", None, message)
            }
            hl_backup::BackupError::Core(error) => Self::from(error),
            hl_backup::BackupError::Ingress(error) => Self::from(error),
            hl_backup::BackupError::Secrets(error) => Self::from(error),
        }
    }
}
