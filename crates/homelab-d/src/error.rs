use std::path::PathBuf;

use hl_ipc::{IpcFailure, StorageError};
use thiserror::Error;

/// Typed errors produced by the control daemon.
#[derive(Debug, Error)]
pub enum DaemonError {
    #[error("failed to read or write {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to parse or serialize daemon JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("core operation failed: {0}")]
    Core(#[from] hl_core::CoreError),

    #[error("docker operation failed: {0}")]
    Docker(#[from] hl_docker::DockerError),

    #[error("ingress operation failed: {0}")]
    Ingress(#[from] hl_ingress::IngressError),

    #[error("backup operation failed: {0}")]
    Backup(#[from] hl_backup::BackupError),

    #[error("secret operation failed: {0}")]
    Secrets(#[from] hl_secrets::SecretsError),

    #[error("durable state or journal operation failed: {0}")]
    Storage(#[from] StorageError),

    #[error("manifest does not define stack '{0}'")]
    UnknownStack(String),

    #[error("git operation failed: {0}")]
    Git(String),

    #[error("local IPC failed: {0}")]
    Ipc(String),

    #[error("background task failed: {0}")]
    Task(String),

    #[error("invalid GitHub webhook signature")]
    InvalidSignature,
}

/// Convenience result alias for `homelab-d`.
pub type DaemonResult<T> = Result<T, DaemonError>;

impl From<DaemonError> for IpcFailure {
    fn from(error: DaemonError) -> Self {
        match error {
            DaemonError::Io { path, source } => Self::Io {
                path,
                detail: source.to_string(),
            },
            DaemonError::Json(error) => Self::Protocol {
                detail: error.to_string(),
            },
            DaemonError::Core(error) => from_core(error),
            DaemonError::Docker(error) => Self::Operation {
                detail: error.to_string(),
            },
            DaemonError::Ingress(error) => Self::Operation {
                detail: error.to_string(),
            },
            DaemonError::Backup(error) => Self::Operation {
                detail: error.to_string(),
            },
            DaemonError::Secrets(hl_secrets::SecretsError::MissingKey(detail)) => {
                Self::MissingCredentials { context: detail }
            }
            DaemonError::Secrets(error) => Self::Operation {
                detail: error.to_string(),
            },
            DaemonError::Storage(error) => from_storage(error),
            DaemonError::UnknownStack(stack) => Self::MissingStack { stack },
            DaemonError::Git(detail) | DaemonError::Ipc(detail) | DaemonError::Task(detail) => {
                Self::Operation { detail }
            }
            DaemonError::InvalidSignature => Self::Operation {
                detail: "invalid GitHub webhook signature".to_owned(),
            },
        }
    }
}

fn from_storage(error: StorageError) -> IpcFailure {
    match error {
        StorageError::Io { path, source } => IpcFailure::Io {
            path,
            detail: source.to_string(),
        },
        StorageError::Encode(error) => IpcFailure::Protocol {
            detail: error.to_string(),
        },
        StorageError::Core(error) => from_core(error),
    }
}

fn from_core(error: hl_core::CoreError) -> IpcFailure {
    match error {
        hl_core::CoreError::Io { path, source } => IpcFailure::Io {
            path,
            detail: source.to_string(),
        },
        hl_core::CoreError::Validation(detail) => IpcFailure::Operation { detail },
        hl_core::CoreError::TomlParse(error) => IpcFailure::Protocol {
            detail: error.to_string(),
        },
        hl_core::CoreError::TomlSerialize(error) => IpcFailure::Protocol {
            detail: error.to_string(),
        },
        hl_core::CoreError::AcmeOwnership { path, fix } => IpcFailure::Operation {
            detail: format!(
                "ACME storage {} is owned by root; run `{fix}` to hand it to the homelab user",
                path.display()
            ),
        },
    }
}
