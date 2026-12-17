//! Structured error mapping for terminal dashboard failures.

use std::path::PathBuf;

use thiserror::Error;

/// Typed errors surfaced in TUI startup and refresh status banners.
#[derive(Debug, Error)]
pub enum TuiError {
    /// The manifest file could not be read.
    #[error("failed to read manifest at {path}: {source}")]
    ManifestRead {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    /// The manifest could not be parsed.
    #[error("failed to parse homelab.toml: {0}")]
    ManifestParse(#[source] hl_core::CoreError),

    /// Durable daemon state could not be loaded.
    #[error("control-plane storage failed: {0}")]
    Storage(#[from] hl_ipc::StorageError),

    /// A daemon IPC request failed or reported a structured failure.
    #[error("daemon IPC failed: {0}")]
    Ipc(#[from] hl_ipc::IpcError),
}
