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

impl Exposure {
    /// Returns the canonical lowercase label for this exposure tier.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::ZeroTrust => "zero-trust",
            Self::Tailscale => "tailscale",
            Self::Internal => "internal",
        }
    }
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

impl RouteConfig {
    /// Returns the fully qualified hostname for this route under `domain`.
    ///
    /// A subdomain that already contains a dot is used as-is. An empty
    /// subdomain, which only internal routes may carry, resolves to the
    /// bare domain.
    #[must_use]
    pub fn hostname(&self, domain: &str) -> String {
        let subdomain = self.subdomain.trim();
        if subdomain.is_empty() {
            domain.trim().to_owned()
        } else if subdomain.contains('.') {
            subdomain.to_owned()
        } else {
            format!("{subdomain}.{}", domain.trim())
        }
    }
}
