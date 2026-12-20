//! Cloudflare DNS dry-run built from the manifest and live zone records.

use hl_core::Manifest;
use hl_ingress::{DnsChange, IngressProvider, plan_dns_changes, plan_ingress, tunnel_id};
use hl_secrets::VaultData;
use serde::Serialize;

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

pub(crate) async fn plan(manifest: &Manifest, vault: &VaultData) -> DnsPlan {
    let Some(tunnel) = tunnel_id(manifest, vault) else {
        return skipped("Cloudflare tunnel id is not configured");
    };
    let desired = plan_ingress(manifest, &tunnel).dns;
    let Some(token) = vault.admin_value_case_tolerant(&manifest.ingress.cf_api_token_key) else {
        return skipped("Cloudflare API credentials are not configured");
    };
    let Some(account) = vault.admin_value_case_tolerant(&manifest.ingress.cf_account_id_key) else {
        return skipped("Cloudflare API credentials are not configured");
    };
    let Some(zone) = vault.admin_value_case_tolerant(&manifest.ingress.cf_zone_id_key) else {
        return skipped("Cloudflare API credentials are not configured");
    };
    let client = match hl_ingress::CloudflareClient::new(token, account, zone) {
        Ok(client) => client,
        Err(error) => return skipped(&format!("Cloudflare HTTP client setup failed: {error}")),
    };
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
