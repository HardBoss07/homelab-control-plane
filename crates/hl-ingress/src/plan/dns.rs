//! Cloudflare DNS dry-run built from the manifest and live zone records.

use hl_core::Manifest;
use hl_secrets::VaultData;
use serde::Serialize;

use crate::cloudflare::{
    CloudflareClient, DnsChange, IngressProvider, plan_dns_changes, plan_ingress,
};
use crate::finalize::tunnel_id;

/// Cloudflare DNS operations the next reconcile would apply.
#[derive(Debug, Clone, Default, Serialize)]
pub struct DnsPlan {
    pub skipped: bool,
    pub reason: Option<String>,
    pub changes: Vec<DnsChangePlan>,
}

/// One planned DNS mutation without the record identifier.
#[derive(Debug, Clone, Serialize)]
pub struct DnsChangePlan {
    pub action: &'static str,
    pub name: String,
    pub content: Option<String>,
}

/// Resolved Cloudflare inputs or the reason DNS planning was skipped.
pub enum DnsPlanSource {
    Skipped(String),
    Client {
        tunnel_id: String,
        client: CloudflareClient,
    },
}

impl std::fmt::Debug for DnsPlanSource {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Skipped(reason) => formatter.debug_tuple("Skipped").field(reason).finish(),
            Self::Client { tunnel_id, .. } => formatter
                .debug_struct("Client")
                .field("tunnel_id", tunnel_id)
                .finish_non_exhaustive(),
        }
    }
}

/// Resolves DNS plan inputs while a vault handle is available.
#[must_use]
pub fn prepare_dns_plan(manifest: &Manifest, vault: &VaultData) -> DnsPlanSource {
    let Some(tunnel) = tunnel_id(manifest, vault) else {
        return DnsPlanSource::Skipped("Cloudflare tunnel id is not configured".to_owned());
    };
    let Some(token) = vault.admin_value_case_tolerant(&manifest.ingress.cf_api_token_key) else {
        return DnsPlanSource::Skipped("Cloudflare API credentials are not configured".to_owned());
    };
    let Some(account) = vault.admin_value_case_tolerant(&manifest.ingress.cf_account_id_key) else {
        return DnsPlanSource::Skipped("Cloudflare API credentials are not configured".to_owned());
    };
    let Some(zone) = vault.admin_value_case_tolerant(&manifest.ingress.cf_zone_id_key) else {
        return DnsPlanSource::Skipped("Cloudflare API credentials are not configured".to_owned());
    };
    match CloudflareClient::new(token, account, zone) {
        Ok(client) => DnsPlanSource::Client {
            tunnel_id: tunnel,
            client,
        },
        Err(error) => {
            DnsPlanSource::Skipped(format!("Cloudflare HTTP client setup failed: {error}"))
        }
    }
}

/// Plans Cloudflare DNS changes from the manifest and vault credentials.
pub async fn plan_dns(manifest: &Manifest, vault: &VaultData) -> DnsPlan {
    let source = prepare_dns_plan(manifest, vault);
    plan_dns_with_source(manifest, source).await
}

/// Completes a DNS plan from inputs resolved by [`prepare_dns_plan`].
pub async fn plan_dns_with_source(manifest: &Manifest, source: DnsPlanSource) -> DnsPlan {
    match source {
        DnsPlanSource::Skipped(reason) => skipped(&reason),
        DnsPlanSource::Client { tunnel_id, client } => {
            plan_dns_with_client(manifest, &tunnel_id, &client).await
        }
    }
}

async fn plan_dns_with_client(
    manifest: &Manifest,
    tunnel_id: &str,
    client: &CloudflareClient,
) -> DnsPlan {
    let desired = plan_ingress(manifest, tunnel_id).dns;
    match client.list_dns_records().await {
        Ok(existing) => DnsPlan {
            skipped: false,
            reason: None,
            changes: plan_dns_changes(&desired, &existing)
                .into_iter()
                .map(describe)
                .collect(),
        },
        Err(error) => skipped(&format!("Cloudflare DNS lookup failed: {error}")),
    }
}

fn skipped(reason: &str) -> DnsPlan {
    DnsPlan {
        skipped: true,
        reason: Some(reason.to_owned()),
        changes: Vec::new(),
    }
}

fn describe(change: DnsChange) -> DnsChangePlan {
    match change {
        DnsChange::Create(record) => DnsChangePlan {
            action: "create",
            name: record.name,
            content: Some(record.content),
        },
        DnsChange::Update { record, .. } => DnsChangePlan {
            action: "update",
            name: record.name,
            content: Some(record.content),
        },
        DnsChange::Delete { name, .. } => DnsChangePlan {
            action: "delete",
            name,
            content: None,
        },
    }
}
