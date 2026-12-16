use std::path::PathBuf;

use thiserror::Error;

/// Typed errors surfaced by MCP tools and JSON-RPC handling.
#[derive(Debug, Error)]
pub enum McpError {
    #[error("unknown tool '{0}'")]
    UnknownTool(String),

    #[error("invalid arguments: {0}")]
    InvalidArguments(String),

    #[error("TOTP code is required for this action")]
    TotpRequired,

    #[error("TOTP verification failed: {0}")]
    TotpInvalid(String),

    #[error("manifest does not define stack '{0}'")]
    UnknownStack(String),

    #[error("provider failure: {0}")]
    Provider(String),

    #[error("failed to read or write {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("core operation failed: {0}")]
    Core(#[from] hl_core::CoreError),

    #[error("secret operation failed: {0}")]
    Secrets(#[from] hl_secrets::SecretsError),

    #[error("log operation failed: {0}")]
    Log(#[from] hl_log::LogError),

    #[error("daemon IPC operation failed: {0}")]
    Ipc(#[from] hl_ipc::IpcError),

    #[error("durable state operation failed: {0}")]
    Storage(#[from] hl_ipc::StorageError),

    #[error("JSON operation failed: {0}")]
    Json(#[from] serde_json::Error),
}

/// Convenience result alias for `hl-mcp`.
pub type McpResult<T> = Result<T, McpError>;
