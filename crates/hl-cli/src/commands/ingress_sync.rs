//! Offline-safe remote ingress sync for CLI command flows.
//!
//! Every committed manifest change funnels through `sync` so the
//! manifest-derived desired state reaches Traefik, the local cloudflared
//! config, and the remote Cloudflare tunnel, DNS, and Access state in one
//! deterministic pass. A process-wide offline flag lets test fixtures and
//! air-gapped runs skip the remote stages without changing command
//! signatures.

use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use hl_core::{Manifest, PathLayout};
use hl_ingress::{CloudflareClient, DnsOutcome, IngressSyncSummary};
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

/// Recreates the cloudflared container after its local config changed.
///
/// Mirrors the daemon scheduler: prefers the installed Compose file so the
/// homelab uid and gid mapping is reapplied, and falls back to a plain
/// restart when the deploy template is absent. Does nothing while the
/// offline flag is set.
pub async fn reload_cloudflared(
    layout: &PathLayout,
    manifest: &Manifest,
    prompt: &mut dyn Prompt,
) -> Result<()> {
    if REMOTE_SYNC_DISABLED.load(Ordering::SeqCst) {
        return Ok(());
    }
    let container = hl_core::core_ingress_container_name(hl_core::CORE_INGRESS_CLOUDFLARED_SERVICE);
    let compose = layout
        .root()
        .join("deploy")
        .join("core-ingress")
        .join("compose.yml");
    let mut command = tokio::process::Command::new("docker");
    if compose.is_file() {
        let (uid, gid) = hl_core::user_uid_gid("homelab").unwrap_or((999, 987));
        command
            .args(["compose", "-f"])
            .arg(&compose)
            .args(["up", "-d", "--force-recreate", "cloudflared"])
            .env("TAILSCALE_IP", &manifest.node.tailscale_ip)
            .env("HOMELAB_UID", uid.to_string())
            .env("HOMELAB_GID", gid.to_string());
    } else {
        command.args(["restart", container.as_str()]);
    }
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
    prompt.message(&format!("Reloaded the '{container}' container."))?;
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
            "Rewrote the local cloudflared config.yml; restarting the cloudflared container applies it.",
        )?;
    }
    Ok(())
}
