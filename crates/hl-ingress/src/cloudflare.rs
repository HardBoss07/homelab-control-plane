use async_trait::async_trait;
use hl_core::{Exposure, Manifest};
use serde::{Deserialize, Serialize};

use crate::error::IngressResult;
use crate::traefik::HTTPS_PORT;

mod admin;
pub mod client;
pub mod reconcile;

pub use client::{CloudflareClient, CreatedTunnel};
pub use reconcile::reconcile;

/// Minimal tunnel descriptor returned by the account tunnel list endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelSummary {
    pub id: String,
    pub name: String,
}

/// Host name of the Traefik container reached through the tunnel.
pub const TRAEFIK_TUNNEL_HOST: &str = "traefik";
/// Cloudflare API base URL.
pub const CLOUDFLARE_API_BASE: &str = "https://api.cloudflare.com/client/v4";
/// Name prefix marking Access applications owned by this control plane.
pub const MANAGED_ACCESS_APP_PREFIX: &str = "homelab-";
/// Page size requested from Cloudflare list endpoints.
pub const CF_PAGE_SIZE: &str = "100";
/// Lifetime of a Cloudflare Access application session.
pub const ACCESS_SESSION_DURATION: &str = "24h";
/// HTTP status served by the catch-all tunnel rule.
pub const FALLBACK_HTTP_STATUS: u16 = 404;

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

/// Single tunnel ingress rule. A missing hostname acts as the catch-all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelRule {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    pub service: String,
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
    /// Emails allowed by the policy. Empty means "same domain" restriction.
    pub allowed_emails: Vec<String>,
    /// Domain used for the identity restriction when `allowed_emails` is empty.
    pub allowed_domain: String,
}

/// Live Cloudflare Access application reported by the provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessApplication {
    pub id: String,
    pub name: String,
    pub domain: String,
}

/// Desired Cloudflare state compiled from the manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesiredIngress {
    pub tunnel: TunnelConfiguration,
    pub dns: Vec<DnsRecord>,
    pub access: Vec<AccessPolicy>,
}

/// Planned mutation for one DNS record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DnsChange {
    Create(DnsRecord),
    Update { id: String, record: DnsRecord },
    Delete { id: String, name: String },
}

/// Summary of one reconciliation pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconcileReport {
    pub tunnel_rules: usize,
    pub dns_changes: Vec<DnsChange>,
    pub access_policies: usize,
}

/// Executes Cloudflare mutations. Tests supply an in-memory implementation.
#[async_trait]
pub trait IngressProvider: Send + Sync {
    async fn put_tunnel_config(
        &self,
        tunnel_id: &str,
        config: &TunnelConfiguration,
    ) -> IngressResult<()>;
    /// Fetches the live tunnel configuration when the provider supports it.
    async fn get_tunnel_config(
        &self,
        _tunnel_id: &str,
    ) -> IngressResult<Option<TunnelConfiguration>> {
        Ok(None)
    }
    async fn list_dns_records(&self) -> IngressResult<Vec<DnsRecord>>;
    async fn create_dns_record(&self, record: &DnsRecord) -> IngressResult<()>;
    async fn update_dns_record(&self, id: &str, record: &DnsRecord) -> IngressResult<()>;
    async fn delete_dns_record(&self, id: &str) -> IngressResult<()>;
    async fn put_access_policy(&self, policy: &AccessPolicy) -> IngressResult<()>;
    /// Lists live Access applications so stale ones can be revoked.
    async fn list_access_applications(&self) -> IngressResult<Vec<AccessApplication>> {
        Ok(Vec::new())
    }
    /// Deletes an Access application that is no longer desired.
    async fn delete_access_application(&self, _id: &str) -> IngressResult<()> {
        Ok(())
    }
}

/// Compiles public and Zero Trust routes into tunnel rules, DNS records, and Access apps.
#[must_use]
pub fn plan_ingress(manifest: &Manifest, tunnel_id: &str) -> DesiredIngress {
    let mut rules = Vec::new();
    let mut dns = Vec::new();
    let mut access = Vec::new();

    for (stack_name, stack) in &manifest.stacks {
        for (index, route) in stack.routes.iter().enumerate() {
            if !matches!(route.exposure, Exposure::Public | Exposure::ZeroTrust) {
                continue;
            }
            if route.subdomain.trim().is_empty() {
                continue;
            }
            let hostname = full_hostname(&manifest.node.domain, &route.subdomain);
            rules.push(TunnelRule {
                hostname: Some(hostname.clone()),
                service: format!("https://{TRAEFIK_TUNNEL_HOST}:{HTTPS_PORT}"),
            });
            dns.push(DnsRecord::tunnel_cname(hostname.clone(), tunnel_id));
            if route.exposure == Exposure::ZeroTrust {
                access.push(AccessPolicy {
                    name: format!("{MANAGED_ACCESS_APP_PREFIX}{stack_name}-{index}-{hostname}"),
                    domain: hostname,
                    decision: "allow".into(),
                    allowed_emails: manifest.ingress.access_emails.clone(),
                    allowed_domain: manifest.node.domain.clone(),
                });
            }
        }
    }

    admin::push_admin_ingress(manifest, tunnel_id, &mut rules, &mut dns, &mut access);

    rules.push(TunnelRule {
        hostname: None,
        service: format!("http_status:{FALLBACK_HTTP_STATUS}"),
    });
    DesiredIngress {
        tunnel: TunnelConfiguration {
            config: TunnelConfig { ingress: rules },
        },
        dns,
        access,
    }
}

/// Plans create, update, and orphan-delete operations for DNS records.
///
/// Deletes are limited to records pointing at this plan's tunnel, so unrelated
/// CNAME records in the zone are left untouched.
#[must_use]
pub fn plan_dns_changes(desired: &[DnsRecord], existing: &[DnsRecord]) -> Vec<DnsChange> {
    let mut changes = Vec::new();
    for wanted in desired {
        match existing.iter().find(|record| record.name == wanted.name) {
            Some(found) if found.content == wanted.content && found.proxied == wanted.proxied => {}
            Some(found) => match &found.id {
                Some(id) => changes.push(DnsChange::Update {
                    id: id.clone(),
                    record: wanted.clone(),
                }),
                None => changes.push(DnsChange::Create(wanted.clone())),
            },
            None => changes.push(DnsChange::Create(wanted.clone())),
        }
    }
    for found in existing {
        let managed = desired.iter().any(|wanted| wanted.name == found.name);
        let owned = desired
            .iter()
            .any(|wanted| wanted.content == found.content && found.record_type == "CNAME");
        if !managed
            && owned
            && let Some(id) = &found.id
        {
            changes.push(DnsChange::Delete {
                id: id.clone(),
                name: found.name.clone(),
            });
        }
    }
    changes
}

fn full_hostname(domain: &str, subdomain: &str) -> String {
    let subdomain = subdomain.trim();
    if subdomain.contains('.') {
        subdomain.to_owned()
    } else {
        format!("{subdomain}.{}", domain.trim())
    }
}
