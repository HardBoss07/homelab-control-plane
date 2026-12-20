use std::path::PathBuf;

use thiserror::Error;

/// Typed errors produced by the log tailer.
#[derive(Debug, Error)]
pub enum LogError {
    #[error("invalid regular expression: {0}")]
    InvalidPattern(#[from] regex::Error),

    #[error("invalid --since window '{0}': use a duration such as 15m, 2h, or 7d")]
    InvalidSince(String),

    #[error("invalid time window '{0}': use an ISO 8601 timestamp such as 2026-12-12T00:00:00Z")]
    InvalidWindow(String),

    #[error("search pattern exceeds the {0} character limit")]
    PatternTooLong(usize),

    #[error("failed to read or write {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to start docker compose logs for stack '{stack}': {source}")]
    Spawn {
        stack: String,
        #[source]
        source: std::io::Error,
    },

    #[error("docker compose logs for stack '{stack}' did not expose {stream}")]
    Pipe { stack: String, stream: &'static str },

    #[error("failed to read docker compose logs for stack '{stack}': {source}")]
    Read {
        stack: String,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to wait for docker compose logs for stack '{stack}': {source}")]
    Wait {
        stack: String,
        #[source]
        source: std::io::Error,
    },

    #[error("docker compose logs for stack '{stack}' failed with {status}: {stderr}")]
    Exit {
        stack: String,
        status: std::process::ExitStatus,
        stderr: String,
    },

    #[error("failed to write log output: {0}")]
    Output(#[source] std::io::Error),

    #[error("log output lock was poisoned")]
    Poisoned,

    #[error("log stream thread for stack '{stack}' panicked")]
    ThreadPanic { stack: String },
}

/// Convenience result alias for `hl-log`.
pub type LogResult<T> = Result<T, LogError>;
