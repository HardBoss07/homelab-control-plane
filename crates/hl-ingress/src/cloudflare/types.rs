//! Cloudflare Tunnel, DNS, and Access model types.

use serde::{Deserialize, Serialize};

/// Cloudflare Tunnel configuration envelope.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelConfiguration {
    pub config: TunnelConfig,
}

/// Tunnel ingress rule array.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelConfig {
    pub ingress: Vec<TunnelRule>,
}

/// Origin request options for a tunnel ingress rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OriginRequestConfig {
    #[serde(
        default,
        rename = "noTLSVerify",
        skip_serializing_if = "Option::is_none"
    )]
    pub no_tls_verify: Option<bool>,
}

/// Single tunnel ingress rule. A missing hostname acts as the catch-all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    pub service: String,
    #[serde(
        default,
        rename = "originRequest",
        skip_serializing_if = "Option::is_none"
    )]
    pub origin_request: Option<OriginRequestConfig>,
}

impl TunnelRule {
    /// Builds a tunnel ingress rule targeting the local Traefik HTTPS entrypoint.
    #[must_use]
    pub fn traefik_https(hostname: impl Into<String>) -> Self {
        Self {
            hostname: Some(hostname.into()),
            service: format!(
                "https://{}:{}",
                super::TRAEFIK_TUNNEL_HOST,
                crate::traefik::HTTPS_PORT
            ),
            origin_request: Some(OriginRequestConfig {
                no_tls_verify: Some(true),
            }),
        }
    }
}

/// Proxied CNAME record managed for a routed hostname.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DnsRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub name: String,
    pub content: String,
    #[serde(rename = "type")]
    pub record_type: String,
    pub proxied: bool,
}

impl DnsRecord {
    /// Builds a proxied CNAME pointing at the tunnel.
    #[must_use]
    pub fn tunnel_cname(hostname: impl Into<String>, tunnel_id: &str) -> Self {
        Self {
            id: None,
            name: hostname.into(),
            content: format!("{tunnel_id}.cfargotunnel.com"),
            record_type: "CNAME".into(),
            proxied: true,
        }
    }
}

/// Cloudflare Access application applied to a Zero Trust hostname.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessPolicy {
    pub name: String,
    pub domain: String,
    pub decision: String,
    /// Emails allowed by the policy. When empty on an allow policy the
    /// application fails closed and grants no access until identities are
    /// configured; it never widens to an Allow-Everyone rule.
    pub allowed_emails: Vec<String>,
}

impl AccessPolicy {
    /// True when an allow policy carries no identities and must fail closed.
    ///
    /// The Cloudflare application is created with no access policies, so
    /// Cloudflare denies every request to its domain until `access_emails`
    /// is populated. A bypass policy is never closed.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.decision == "allow" && self.allowed_emails.is_empty()
    }
}

/// Live Cloudflare Access application reported by the provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessApplication {
    pub id: String,
    pub name: String,
    pub domain: String,
}
