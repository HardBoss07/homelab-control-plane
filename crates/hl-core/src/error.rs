use std::path::PathBuf;
use thiserror::Error;

/// Typed errors produced by core domain and filesystem operations.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("filesystem operation failed at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to parse TOML manifest: {0}")]
    TomlParse(#[from] toml::de::Error),

    #[error("failed to serialize TOML manifest: {0}")]
    TomlSerialize(#[from] toml::ser::Error),

    #[error("manifest validation failed: {0}")]
    Validation(String),

    #[error("ACME storage {path} is owned by root; run `{fix}` to hand it to the homelab user")]
    AcmeOwnership { path: PathBuf, fix: String },
}

/// Convenience result alias for `hl-core`.
pub type CoreResult<T> = Result<T, CoreError>;
