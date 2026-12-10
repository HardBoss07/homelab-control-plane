use std::path::PathBuf;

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
