//! Optional Cloudflare cleanup performed during a wipe before local secrets
//! are deleted. Missing credentials or API failures are reported and never
//! prevent the local wipe from continuing.

use std::collections::BTreeSet;

use hl_core::{Manifest, PathLayout};
use hl_ingress::{CloudflareClient, IngressProvider, MANAGED_ACCESS_APP_PREFIX};
use hl_secrets::VaultData;

/// Outcome of the Cloudflare cleanup phase.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CloudflareCleanupReport {
    /// Remote resources deleted successfully.
    pub removed: Vec<String>,
    /// Remote resources that were already absent.
    pub skipped: Vec<String>,
    /// Credential, transport, or API failures.
    pub failures: Vec<String>,
    /// Informational messages for the operator.
    pub notes: Vec<String>,
}

/// Loads the manifest, vault, and saved identity, then removes the
/// Cloudflare Tunnel, DNS CNAMEs pointing to the tunnel, and 'homelab-' Access apps.
pub async fn cleanup_layout(layout: &PathLayout) -> CloudflareCleanupReport {
    let mut report = CloudflareCleanupReport::default();
    let manifest = match crate::util::read_manifest(layout) {
        Ok(manifest) => manifest,
        Err(error) => {
            report
                .failures
                .push(format!("Cloudflare cleanup skipped: {error}"));
            return report;
        }
    };
    let identity = match crate::identity::load_identity(layout) {
        Ok(identity) => identity,
        Err(error) => {
            report.failures.push(format!(
                "Cloudflare cleanup skipped: cannot load the age identity ({error})"
            ));
            return report;
        }
    };
    let vault = match hl_secrets::load_vault(layout, &identity) {
        Ok(vault) => vault,
        Err(error) => {
            report.failures.push(format!(
                "Cloudflare cleanup skipped: cannot read the vault ({error})"
            ));
            return report;
        }
    };
    let Some((client, tunnel_id)) = client_from_vault(&manifest, &vault, &mut report) else {
        return report;
    };
    let remote = cleanup_with_client(&manifest, &client, &tunnel_id).await;
    report.removed.extend(remote.removed);
    report.skipped.extend(remote.skipped);
    report.failures.extend(remote.failures);
    report.notes.extend(remote.notes);
    report
}

fn client_from_vault(
    manifest: &Manifest,
    vault: &VaultData,
    report: &mut CloudflareCleanupReport,
) -> Option<(CloudflareClient, String)> {
    let ingress = &manifest.ingress;
    let mut missing = Vec::new();
    let token = lookup(vault, &ingress.cf_api_token_key, &mut missing);
    let account = lookup(vault, &ingress.cf_account_id_key, &mut missing);
    let zone = lookup(vault, &ingress.cf_zone_id_key, &mut missing);
    let tunnel_id = lookup(vault, &ingress.cf_tunnel_id_key, &mut missing);
    if !missing.is_empty() {
        report.failures.push(format!(
            "missing Cloudflare credential(s) in vault.age: {}",
            missing.join(", ")
        ));
        return None;
    }
    let (Some(token), Some(account), Some(zone), Some(tunnel_id)) =
        (token, account, zone, tunnel_id)
    else {
        return None;
    };
    match CloudflareClient::new(token, account, zone) {
        Ok(client) => Some((client, tunnel_id)),
        Err(error) => {
            report.failures.push(format!(
                "failed to build the Cloudflare API client: {error}"
            ));
            None
        }
    }
}

fn lookup(vault: &VaultData, key: &str, missing: &mut Vec<String>) -> Option<String> {
    vault
        .admin_value_case_tolerant(key)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .or_else(|| {
            missing.push(key.to_owned());
            None
        })
}

/// Removes Access applications, DNS CNAMEs pointing to the tunnel, and the tunnel.
pub async fn cleanup_with_client(
    manifest: &Manifest,
    client: &CloudflareClient,
    tunnel_id: &str,
) -> CloudflareCleanupReport {
    let mut report = CloudflareCleanupReport::default();
    delete_access_apps(client, &mut report).await;
    delete_dns_records(manifest, client, tunnel_id, &mut report).await;
    match client.delete_tunnel(tunnel_id).await {
        Ok(()) => report
            .removed
            .push(format!("Cloudflare Tunnel {tunnel_id}")),
        Err(error) if is_not_found(&error.to_string()) => report
            .skipped
            .push(format!("Cloudflare Tunnel {tunnel_id} (already absent)")),
        Err(error) => report.failures.push(format!(
            "failed to delete Cloudflare Tunnel {tunnel_id}: {error}"
        )),
    }
    report
}

async fn delete_access_apps(client: &CloudflareClient, report: &mut CloudflareCleanupReport) {
    let apps = match client.list_access_applications().await {
        Ok(apps) => apps,
        Err(error) => {
            report.failures.push(format!(
                "failed to list Cloudflare Access applications: {error}"
            ));
            return;
        }
    };
    let mut matched = false;
    for app in apps
        .iter()
        .filter(|app| app.name.starts_with(MANAGED_ACCESS_APP_PREFIX))
    {
        matched = true;
        match client.delete_access_application(&app.id).await {
            Ok(()) => report
                .removed
                .push(format!("Access application '{}' ({})", app.name, app.id)),
            Err(error) if is_not_found(&error.to_string()) => report.skipped.push(format!(
                "Access application '{}' (already absent)",
                app.name
            )),
            Err(error) => report.failures.push(format!(
                "failed to delete Access application '{}' ({}): {error}",
                app.name, app.id
            )),
        }
    }
    if !matched {
        report
            .skipped
            .push("no 'homelab-' Cloudflare Access applications found".to_owned());
    }
}

async fn delete_dns_records(
    manifest: &Manifest,
    client: &CloudflareClient,
    tunnel_id: &str,
    report: &mut CloudflareCleanupReport,
) {
    let records = match client.list_dns_records().await {
        Ok(records) => records,
        Err(error) => {
            report
                .failures
                .push(format!("failed to list Cloudflare DNS records: {error}"));
            return;
        }
    };
    let desired = hl_ingress::plan_ingress(manifest, tunnel_id);
    let planned_names: BTreeSet<String> = desired
        .dns
        .iter()
        .map(|record| record.name.to_ascii_lowercase())
        .collect();
    let tunnel_target = format!("{tunnel_id}.cfargotunnel.com");
    let mut matched = false;
    for record in records {
        let is_cname = record.record_type.eq_ignore_ascii_case("CNAME");
        if !is_cname {
            continue;
        }
        if !record.content.eq_ignore_ascii_case(&tunnel_target) {
            if planned_names.contains(&record.name.to_ascii_lowercase()) {
                matched = true;
                report.skipped.push(format!(
                    "DNS CNAME {} points to {} instead of {tunnel_target}; remove it manually if desired",
                    record.name, record.content
                ));
            }
            continue;
        }
        matched = true;
        let Some(id) = record.id.as_deref() else {
            report.failures.push(format!(
                "DNS CNAME {} has no Cloudflare record id; remove it manually",
                record.name
            ));
            continue;
        };
        match client.delete_dns_record(id).await {
            Ok(()) => report
                .removed
                .push(format!("DNS CNAME {} ({id})", record.name)),
            Err(error) if is_not_found(&error.to_string()) => report
                .skipped
                .push(format!("DNS CNAME {} (already absent)", record.name)),
            Err(error) => report.failures.push(format!(
                "failed to delete DNS CNAME {}: {error}",
                record.name
            )),
        }
    }
    if !matched {
        report
            .skipped
            .push("no DNS CNAME records pointing to the tunnel found".to_owned());
    }
}

fn is_not_found(message: &str) -> bool {
    let lowered = message.to_ascii_lowercase();
    lowered.contains("not found")
        || lowered.contains("no such")
        || lowered.contains("does not exist")
}
