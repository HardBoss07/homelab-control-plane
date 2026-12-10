use std::path::PathBuf;

use thiserror::Error;

/// Typed errors produced by upstream repository and preset inspection.
#[derive(Debug, Error)]
pub enum InspectError {
    #[error("inspected source is missing a required file: {0}")]
    MissingFile(String),

    #[error("unsupported source layout: {0}")]
    UnsupportedSource(String),

    #[error("invalid preset definition: {0}")]
    InvalidPreset(String),

    #[error("failed to read inspection input at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to parse Compose YAML: {0}")]
    Yaml(#[from] serde_yaml_ng::Error),

    #[error("failed to parse preset TOML: {0}")]
    Toml(#[from] toml::de::Error),
}

/// Convenience result alias for `hl-inspect`.
pub type InspectResult<T> = Result<T, InspectError>;
