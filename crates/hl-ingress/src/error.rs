use std::fmt;
use std::path::PathBuf;

use thiserror::Error;

/// Named stage of a full ingress synchronization run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncStage {
    /// Traefik static and dynamic configuration files.
    TraefikConfig,
    /// Local cloudflared config.yml for the tunnel.
    LocalCloudflaredConfig,
    /// Remote Cloudflare tunnel ingress push.
    TunnelIngress,
    /// Zone DNS CNAME record.
    DnsRecord,
    /// Cloudflare Access application.
    AccessPolicy,
}

impl SyncStage {
    /// Short label used inside error messages.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::TraefikConfig => "Traefik config",
            Self::LocalCloudflaredConfig => "local cloudflared config",
            Self::TunnelIngress => "tunnel ingress push",
            Self::DnsRecord => "DNS record",
            Self::AccessPolicy => "Access application",
        }
    }

    /// Exact retry command for the failed stage.
    #[must_use]
    pub const fn retry_guidance(&self) -> &'static str {
        match self {
            Self::TraefikConfig => "run `hl-cli apply` to rewrite runtime/traefik",
            Self::LocalCloudflaredConfig => {
                "run `hl-cli apply` to rewrite runtime/cloudflared/config.yml, then the daemon recreates the cloudflared container"
            }
            Self::TunnelIngress => {
                "run `hl-cli apply` to re-push the tunnel ingress config to Cloudflare"
            }
            Self::DnsRecord => "run `hl-cli apply` to retry the zone CNAME record",
            Self::AccessPolicy => "run `hl-cli apply` to retry the Access application",
        }
    }
}

impl fmt::Display for SyncStage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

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

    #[error("ingress sync failed during {stage}: {reason}; retry: {guidance}")]
    SyncFailed {
        stage: SyncStage,
        reason: String,
        #[source]
        source: Box<IngressError>,
        guidance: &'static str,
    },

    #[error("core operation failed: {0}")]
    Core(#[from] hl_core::CoreError),

    #[error("secret operation failed: {0}")]
    Secrets(#[from] hl_secrets::SecretsError),
}

/// Convenience result alias for `hl-ingress`.
pub type IngressResult<T> = Result<T, IngressError>;
