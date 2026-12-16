//! Structured error contracts shared across the IPC boundary.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Structured failure reported by the daemon for one request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum IpcFailure {
    /// The manifest does not define the requested stack.
    #[error("manifest does not define stack '{stack}'")]
    MissingStack { stack: String },

    /// Required credentials are not configured for the operation.
    #[error("missing credentials: {context}")]
    MissingCredentials { context: String },

    /// A stack-scoped operation failed.
    #[error("stack '{stack}' failed: {detail}")]
    Stack { stack: String, detail: String },

    /// A non-stack operation failed.
    #[error("operation failed: {detail}")]
    Operation { detail: String },

    /// A filesystem operation failed.
    #[error("failed to access {path}: {detail}")]
    Io { path: PathBuf, detail: String },

    /// A request or response could not be encoded or decoded.
    #[error("IPC protocol failure: {detail}")]
    Protocol { detail: String },
}

/// Transport-level failure raised by an IPC client.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum IpcError {
    /// The daemon endpoint could not be reached.
    #[error("failed to connect to the daemon IPC endpoint")]
    Connect,

    /// Reading or writing the request stream failed.
    #[error("the daemon IPC stream failed")]
    Stream,

    /// The blocking IPC runtime could not be created.
    #[error("failed to start the IPC runtime")]
    Runtime,

    /// The daemon answered with a structured failure.
    #[error("daemon reported failure: {source}")]
    Reported {
        #[source]
        source: IpcFailure,
    },

    /// A frame could not be encoded or decoded.
    #[error("failed to encode or decode an IPC frame")]
    Frame,

    /// The peer closed the connection before answering.
    #[error("the daemon closed the connection before responding")]
    Closed,

    /// The daemon returned a response that does not match the request.
    #[error("unexpected IPC response: {0}")]
    Unexpected(String),
}

/// Typed errors produced by durable state and journal storage.
#[derive(Debug, Error)]
pub enum StorageError {
    /// A filesystem operation failed for one path.
    #[error("failed to read or write {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    /// JSON encoding or decoding failed.
    #[error("failed to parse or serialize daemon JSON: {0}")]
    Encode(#[from] serde_json::Error),

    /// A core filesystem or manifest operation failed.
    #[error("core operation failed: {0}")]
    Core(#[from] hl_core::CoreError),
}

/// Convenience result alias for durable state and journal storage.
pub type StorageResult<T> = Result<T, StorageError>;
