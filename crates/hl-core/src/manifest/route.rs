use serde::{Deserialize, Serialize};

/// Network exposure policy for a routed service endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Exposure {
    Public,
    ZeroTrust,
    Tailscale,
    Internal,
}

/// Ingress route definition compiled into Traefik and Cloudflare rules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RouteConfig {
    pub subdomain: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_prefix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<u32>,
    pub exposure: Exposure,
    pub service: String,
    pub port: u16,
}
