use std::path::PathBuf;

use thiserror::Error;

/// Typed errors produced by Traefik compilation and Cloudflare reconciliation.
#[derive(Debug, Error)]
pub enum IngressError {
    #[error("failed to read or write {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to parse or render Traefik YAML: {0}")]
    Yaml(#[from] serde_yaml_ng::Error),

    #[error("failed to parse or render Cloudflare JSON: {0}")]
    Json(#[from] serde_json::Error),

    #[error("Cloudflare API request failed: {0}")]
    Http(#[from] reqwest::Error),

    #[error("Cloudflare provider rejected the request: {0}")]
    Provider(String),

    #[error("invalid ingress route for stack '{stack}': {reason}")]
    InvalidRoute { stack: String, reason: String },

    #[error("core operation failed: {0}")]
    Core(#[from] hl_core::CoreError),

    #[error("secret operation failed: {0}")]
    Secrets(#[from] hl_secrets::SecretsError),
}

/// Convenience result alias for `hl-ingress`.
pub type IngressResult<T> = Result<T, IngressError>;
