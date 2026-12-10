use std::path::PathBuf;

use thiserror::Error;

/// Typed errors produced by the log tailer.
#[derive(Debug, Error)]
pub enum LogError {
    #[error("invalid regular expression: {0}")]
    InvalidPattern(#[from] regex::Error),

    #[error("invalid --since window '{0}': use a duration such as 15m, 2h, or 7d")]
    InvalidSince(String),

    #[error("failed to read or write {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// Convenience result alias for `hl-log`.
pub type LogResult<T> = Result<T, LogError>;
