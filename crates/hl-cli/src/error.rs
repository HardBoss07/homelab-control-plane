//! Structured error mapping for CLI failures.

use thiserror::Error;

/// Typed errors that preserve IPC and durable storage context.
#[derive(Debug, Error)]
pub enum CliError {
    /// A daemon IPC request failed or reported a structured failure.
    ///
    /// Reserved for CLI commands that call the daemon IPC client; drives exit code 2.
    #[error("daemon IPC failed: {0}")]
    Ipc(#[from] hl_ipc::IpcError),

    /// A durable state or audit journal operation failed.
    #[error("control-plane storage failed: {0}")]
    Storage(#[from] hl_ipc::StorageError),
}

impl CliError {
    /// Returns a stable non-zero exit code for the failure category.
    #[must_use]
    pub const fn exit_code(&self) -> u8 {
        match self {
            Self::Ipc(_) => 2,
            Self::Storage(_) => 1,
        }
    }
}
