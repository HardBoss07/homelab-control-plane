//! Offline-safe remote ingress sync for CLI command flows.
//!
//! Every committed manifest change funnels through `sync` so the
//! manifest-derived desired state reaches Traefik, the local cloudflared
//! config, and the remote Cloudflare tunnel, DNS, and Access state in one
//! deterministic pass. A process-wide offline flag lets test fixtures and
//! air-gapped runs skip the remote stages without changing command
//! signatures.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use hl_core::{Exposure, Manifest, PathLayout};
use hl_ingress::{
    CloudflareClient, DnsOutcome, IngressSyncSummary, RuleOutcome, UAM_BYPASS_RULE_REF,
    under_attack_host_expression,
};
use hl_secrets::VaultData;

use crate::prompts::Prompt;

static REMOTE_SYNC_DISABLED: AtomicBool = AtomicBool::new(false);

/// Disables remote Cloudflare sync for the remainder of this process.
///
/// Test fixtures and offline tooling call this so command flows never issue
/// live Cloudflare API requests. The flag is intentionally one-way and is
/// never re-enabled, so parallel test threads never race on it.
pub fn disable_remote_sync() {
    REMOTE_SYNC_DISABLED.store(true, Ordering::SeqCst);
}

/// Returns true when remote Cloudflare API calls are disabled for this process.
#[must_use]
pub fn remote_sync_disabled() -> bool {
    REMOTE_SYNC_DISABLED.load(Ordering::SeqCst)
}

/// Syncs the manifest-derived ingress state to local files and Cloudflare.
///
/// Returns `None` when sync is intentionally skipped: the offline flag is
/// set, the vault has no tunnel id, or one of the Cloudflare credential keys
/// named by the manifest is missing. Callers run `finalize_core_ingress`
/// first, so local state is already correct on every skip path.
pub async fn sync(
    layout: &PathLayout,
    manifest: &Manifest,
    vault: &VaultData,
    prompt: &mut dyn Prompt,
    tunnel_reused: bool,
) -> Result<Option<IngressSyncSummary>> {
    if REMOTE_SYNC_DISABLED.load(Ordering::SeqCst) {
        return Ok(None);
    }
    let Some(tunnel_id) = hl_ingress::tunnel_id(manifest, vault) else {
        return Ok(None);
    };
    let ingress = &manifest.ingress;
    let (Some(token), Some(account), Some(zone)) = (
        vault.admin_value_case_tolerant(&ingress.cf_api_token_key),
        vault.admin_value_case_tolerant(&ingress.cf_account_id_key),
        vault.admin_value_case_tolerant(&ingress.cf_zone_id_key),
    ) else {
        return Ok(None);
    };
    let client = CloudflareClient::new(token, account, zone)
        .context("failed to build the Cloudflare API client")?;
    let summary = hl_ingress::sync_ingress(layout, manifest, &tunnel_id, &client, tunnel_reused)
        .await
        .context("ingress sync failed")?;
    report(&summary, prompt)?;
    Ok(Some(summary))
}

/// Detects Cloudflare Under Attack mode and upserts the scoped exemption rule.
///
/// The admin hostname is always exempted. Public or Zero Trust stacks are only
/// exempted when their manifest sets `bypass_under_attack = true`. Missing API
/// token permissions print manual remediation guidance instead of failing.
pub async fn ensure_under_attack_exemption(
    manifest: &Manifest,
    vault: &VaultData,
    prompt: &mut dyn Prompt,
) -> Result<()> {
    if remote_sync_disabled() {
        return Ok(());
    }
    let ingress = &manifest.ingress;
    let (Some(token), Some(account), Some(zone)) = (
        vault.admin_value_case_tolerant(&ingress.cf_api_token_key),
        vault.admin_value_case_tolerant(&ingress.cf_account_id_key),
        vault.admin_value_case_tolerant(&ingress.cf_zone_id_key),
    ) else {
        return Ok(());
    };
    let client = CloudflareClient::new(token, account, zone)
        .context("failed to build the Cloudflare API client")?;
    let admin_host = manifest
        .ingress
        .admin_hostname(&manifest.node.domain)
        .trim()
        .to_ascii_lowercase();
    let mut exempt = BTreeSet::from([admin_host.clone()]);
    let mut protected = BTreeSet::new();
    for stack in manifest.stacks.values() {
        for route in &stack.routes {
            if !matches!(route.exposure, Exposure::Public | Exposure::ZeroTrust)
                || route.subdomain.trim().is_empty()
            {
                continue;
            }
            let hostname = route
                .hostname(&manifest.node.domain)
                .trim()
                .to_ascii_lowercase();
            if hostname == admin_host {
                continue;
            }
            if stack.bypass_under_attack {
                exempt.insert(hostname);
            } else {
                protected.insert(hostname);
            }
        }
    }
    protected.retain(|host| !exempt.contains(host));
    let hosts: Vec<String> = exempt.iter().cloned().collect();
    let outcome = client
        .ensure_under_attack_exception(zone, &hosts)
        .await
        .context("failed to check or update Cloudflare Under Attack mode rules")?;
    match outcome {
        RuleOutcome::NotUnderAttack => Ok(()),
        RuleOutcome::Created | RuleOutcome::Updated | RuleOutcome::Unchanged => {
            let action = match outcome {
                RuleOutcome::Created => {
                    format!("Created Configuration Rule \"{UAM_BYPASS_RULE_REF}\"")
                }
                RuleOutcome::Updated => {
                    format!("Updated Configuration Rule \"{UAM_BYPASS_RULE_REF}\"")
                }
                _ => format!("Configuration Rule \"{UAM_BYPASS_RULE_REF}\" is already active"),
            };
            let mut message = format!(
                "[warn] Cloudflare \"I'm Under Attack\" mode is enabled on zone {}.\n       {action}\n       setting security_level=essentially_off for:",
                manifest.node.domain
            );
            for host in &hosts {
                message.push_str(&format!("\n         - {host}"));
            }
            if protected.is_empty() {
                message.push_str(
                    "\n       Public and Zero Trust stacks remain behind Under Attack mode unless opted in:\n         (none)",
                );
            } else {
                message.push_str(
                    "\n       Public and Zero Trust stacks remain behind Under Attack mode unless opted in:",
                );
                for host in &protected {
                    message.push_str(&format!(
                        "\n         - {host} (add bypass_under_attack = true if API/git clients break)"
                    ));
                }
            }
            prompt.message(&message)
        }
        RuleOutcome::MissingPermissions => {
            let expression = under_attack_host_expression(&hosts);
            prompt.message(&format!(
                "[warn] Could not check/update Cloudflare Under Attack mode rules (missing permission).\n       Add \"Zone Settings: Read\" and \"Config Rules: Edit\" to your Cloudflare API token,\n       or create a Configuration Rule manually:\n         Expression: {expression}\n         Setting:    Security Level -> Essentially Off"
            ))
        }
    }
}

/// Recreates the cloudflared container after its local config changed.
///
/// Mirrors the daemon scheduler: prefers the installed Compose file so the
/// homelab uid and gid mapping is reapplied, and falls back to a plain
/// restart when the deploy template is absent. A missing service account
/// fails loudly here instead of substituting a fabricated uid/gid pair.
/// Does nothing while the offline flag is set.
pub async fn reload_cloudflared(
    layout: &PathLayout,
    manifest: &Manifest,
    prompt: &mut dyn Prompt,
) -> Result<()> {
    if REMOTE_SYNC_DISABLED.load(Ordering::SeqCst) {
        return Ok(());
    }
    let layout = layout.clone();
    let manifest = manifest.clone();
    let mut command = tokio::task::spawn_blocking(move || {
        hl_docker::core_cloudflared_command(&layout, &manifest)
    })
    .await
    .context("failed to assemble the cloudflared reload command")??;
    let output = command
        .output()
        .await
        .context("failed to run docker for the cloudflared reload")?;
    if !output.status.success() {
        prompt.message(&format!(
            "cloudflared reload failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))?;
        return Ok(());
    }
    prompt.message(&format!(
        "Reloaded the '{}' container.",
        hl_docker::core_cloudflared_container_name()
    ))?;
    Ok(())
}

fn report(summary: &IngressSyncSummary, prompt: &mut dyn Prompt) -> Result<()> {
    prompt.message(&format!(
        "Synced {} hostname(s) and {} DNS record(s) to Cloudflare tunnel {}.",
        summary.hostnames.len(),
        summary.dns_status.len(),
        summary.tunnel_id
    ))?;
    for status in &summary.dns_status {
        let outcome = match status.outcome {
            DnsOutcome::Created => "created",
            DnsOutcome::Updated => "updated",
            DnsOutcome::Unchanged => "unchanged",
        };
        prompt.message(&format!("  DNS CNAME {}: {outcome}", status.hostname))?;
    }
    if summary.cloudflared_config_changed {
        prompt.message(
            "Rewrote the local cloudflared config.yml. Remote tunnel DNS and Access \
             changes apply immediately; `hl-cli apply` recreates the cloudflared \
             container to pick up the local file.",
        )?;
    }
    Ok(())
}
