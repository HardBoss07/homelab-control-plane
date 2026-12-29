use std::path::PathBuf;

use thiserror::Error;

/// Typed errors produced by compose rendering, process execution, and Docker engine calls.
#[derive(Debug, Error)]
pub enum DockerError {
    #[error("stack configuration is invalid: {0}")]
    InvalidStack(String),

    #[error("refusing bind mount source {raw_source}: {reason}")]
    BindMountRejected { raw_source: String, reason: String },

    #[error("failed to read or write {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to serialize compose YAML: {0}")]
    Yaml(#[from] serde_yaml_ng::Error),

    #[error("failed to run docker compose {command}: exited with status {status}: {stderr}")]
    Compose {
        command: String,
        status: i32,
        stderr: String,
    },

    #[error("failed to start docker compose {command}: {source}")]
    ComposeSpawn {
        command: String,
        #[source]
        source: std::io::Error,
    },

    #[error(transparent)]
    Docker(#[from] bollard::errors::Error),

    #[error(transparent)]
    Core(#[from] hl_core::CoreError),

    #[error(transparent)]
    Secrets(#[from] hl_secrets::SecretsError),

    #[error(transparent)]
    Inspect(#[from] hl_inspect::InspectError),
}

/// Convenience result alias for `hl-docker`.
pub type DockerResult<T> = Result<T, DockerError>;
