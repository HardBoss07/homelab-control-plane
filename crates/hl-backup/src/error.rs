use std::path::PathBuf;

use thiserror::Error;

/// Typed errors produced by backup, restore, and runtime materialization.
#[derive(Debug, Error)]
pub enum BackupError {
    #[error("failed to run `{program}` in stack '{stack}': {detail}")]
    CommandFailed {
        stack: String,
        program: String,
        detail: String,
    },

    #[error("backup pre-hook for stack '{0}' failed")]
    PreHookFailed(String),

    #[error("backup snapshot could not be verified: {0}")]
    SnapshotUnverified(String),

    #[error("backup credentials are missing: {0}")]
    MissingCredential(String),

    #[error("conflicting environment key {key} has different values in {first} and {second}")]
    DuplicateEnvKey {
        key: String,
        first: PathBuf,
        second: PathBuf,
    },

    #[error("another backup run still holds the lock {path}")]
    BackupBusy { path: PathBuf },

    #[error("failed to read or write {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("core operation failed: {0}")]
    Core(#[from] hl_core::CoreError),

    #[error("ingress operation failed: {0}")]
    Ingress(#[from] hl_ingress::IngressError),

    #[error("secret operation failed: {0}")]
    Secrets(#[from] hl_secrets::SecretsError),
}

/// Convenience result alias for `hl-backup`.
pub type BackupResult<T> = Result<T, BackupError>;
