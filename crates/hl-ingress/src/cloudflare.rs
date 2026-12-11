use async_trait::async_trait;
use hl_core::{Exposure, Manifest};
use serde::{Deserialize, Serialize};

use crate::error::IngressResult;

pub mod client;

pub use client::CloudflareClient;

/// Default backend used by cloudflared to reach Traefik.
pub const TRAEFIK_TUNNEL_SERVICE: &str = "https://traefik:443";
/// Cloudflare API base URL.
pub const CLOUDFLARE_API_BASE: &str = "https://api.cloudflare.com/client/v4";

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
                service: TRAEFIK_TUNNEL_SERVICE.into(),
            });
            dns.push(DnsRecord::tunnel_cname(hostname.clone(), tunnel_id));
            if route.exposure == Exposure::ZeroTrust {
                access.push(AccessPolicy {
                    name: format!("{stack_name}-{index}-{hostname}"),
                    domain: hostname,
                    decision: "allow".into(),
                    allowed_emails: manifest.ingress.access_emails.clone(),
                    allowed_domain: manifest.node.domain.clone(),
                });
            }
        }
    }

    rules.push(TunnelRule {
        hostname: None,
        service: "http_status:404".into(),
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

/// Applies the desired Cloudflare state and returns the applied changes.
pub async fn reconcile(
    provider: &dyn IngressProvider,
    manifest: &Manifest,
    tunnel_id: &str,
) -> IngressResult<ReconcileReport> {
    let desired = plan_ingress(manifest, tunnel_id);
    let live = provider.get_tunnel_config(tunnel_id).await?;
    let tunnel_drifted = match live {
        Some(live) => crate::reconciler::check_tunnel_drift(&desired.tunnel, &live)?.needs_repair(),
        None => true,
    };
    if tunnel_drifted {
        provider
            .put_tunnel_config(tunnel_id, &desired.tunnel)
            .await?;
    }

    let existing = provider.list_dns_records().await?;
    let changes = plan_dns_changes(&desired.dns, &existing);
    for change in &changes {
        match change {
            DnsChange::Create(record) => provider.create_dns_record(record).await?,
            DnsChange::Update { id, record } => provider.update_dns_record(id, record).await?,
            DnsChange::Delete { id, .. } => provider.delete_dns_record(id).await?,
        }
    }

    for policy in &desired.access {
        provider.put_access_policy(policy).await?;
    }

    Ok(ReconcileReport {
        tunnel_rules: desired.tunnel.config.ingress.len(),
        dns_changes: changes,
        access_policies: desired.access.len(),
    })
}

fn full_hostname(domain: &str, subdomain: &str) -> String {
    let subdomain = subdomain.trim();
    if subdomain.contains('.') {
        subdomain.to_owned()
    } else {
        format!("{subdomain}.{}", domain.trim())
    }
}
