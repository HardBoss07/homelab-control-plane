use std::path::Path;

use anyhow::{Context, Result, bail};
use hl_backup::{
    BackupCredentials, ComposeBootstrapper, SystemRunner, bootstrap_restore, run_backup,
};
use hl_core::{Manifest, PathLayout};
use hl_docker::DockerEngine;
use hl_secrets::{VaultData, VaultIdentity, export_recovery_bundle, import_recovery_bundle};

use crate::identity::{identity_path, load_identity, save_identity};
use crate::prompts::Prompt;
use crate::service_activation;
use crate::util::{now_unix, read_manifest};

/// Runs pre-hooks, the Restic snapshot, staging purge, and retention pruning.
pub fn run_backup_command(layout: &PathLayout, prompt: &mut dyn Prompt) -> Result<()> {
    let manifest = read_manifest(layout)?;
    let policy = manifest
        .backup
        .as_ref()
        .context("backups are not configured in homelab.toml")?;
    if !policy.enabled {
        bail!("backups are disabled in homelab.toml");
    }

    let identity = load_identity(layout)?;
    let vault = load_vault(layout, &identity)?;
    let credentials = credentials(
        &vault,
        policy.repository_key.as_str(),
        policy.password_key.as_str(),
    )?;
    let report = run_backup(layout, &manifest, &credentials, &SystemRunner)?;
    prompt.message(&format!(
        "Backup complete: {} stack hook(s), staging purged={}, retention pruned={}",
        report.stacks_hooked.len(),
        report.staging_purged,
        report.pruned
    ))?;
    Ok(())
}

/// Exports `config/` and `secrets/` into a passphrase-encrypted recovery bundle.
pub fn export_bundle(layout: &PathLayout, prompt: &mut dyn Prompt, output: &Path) -> Result<()> {
    let identity = load_identity(layout)?;
    let passphrase = prompt.password("Recovery bundle passphrase")?;
    let confirmation = prompt.password("Repeat the recovery bundle passphrase")?;
    if passphrase != confirmation {
        bail!("passphrases do not match");
    }
    let code = prompt.text("Current TOTP code", None)?;
    export_recovery_bundle(
        layout,
        &identity,
        &passphrase,
        code.trim(),
        now_unix(),
        output,
    )?;
    prompt.message(&format!(
        "Recovery bundle written to {}. Store it offline.",
        output.display()
    ))?;
    Ok(())
}

/// Imports a recovery bundle, rematerializes runtime files, and boots stacks in order.
pub async fn bootstrap(
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
    bundle: &Path,
    snapshot: Option<&str>,
) -> Result<()> {
    let passphrase = prompt.password("Recovery bundle passphrase")?;
    let code = prompt.text("Current TOTP code", None)?;
    let secret_key = prompt.password("age identity secret key from your offline backup")?;
    let identity = VaultIdentity::from_secret_key(secret_key.trim())
        .context("the supplied age identity secret key is invalid")?;

    layout.ensure_base_dirs()?;
    import_recovery_bundle(
        layout,
        &identity,
        bundle,
        &passphrase,
        code.trim(),
        now_unix(),
    )?;
    save_identity(layout, &identity)?;

    let manifest = read_manifest(layout)?;
    let vault = load_vault(layout, &identity)?;
    restore_core_ingress(layout, &manifest, &vault)?;
    let engine = DockerEngine::connect_local()
        .context("failed to connect to the Docker Engine for bootstrap")?;
    engine.ensure_default_proxy_network().await?;

    let policy = manifest
        .backup
        .as_ref()
        .context("the restored manifest has no backup configuration")?;
    let credentials = credentials(&vault, &policy.repository_key, &policy.password_key)?;

    let runner = SystemRunner;
    let bootstrapper = ComposeBootstrapper::new(layout, &manifest, &runner);
    let report = bootstrap_restore(
        layout,
        &manifest,
        &vault,
        &credentials,
        &runner,
        &bootstrapper,
        snapshot,
    )?;
    prompt.message(&format!(
        "Restored snapshot '{}', materialized {} .env file(s).",
        report.snapshot, report.env_files
    ))?;
    for stack in report.boot_order {
        prompt.message(&format!("Booted stack '{stack}'."))?;
    }
    service_activation::activate(layout, &manifest, &identity_path(layout), prompt)
}

/// Rewrites Traefik, cloudflared, and Cloudflare token files after a restore.
pub fn restore_core_ingress(
    layout: &PathLayout,
    manifest: &Manifest,
    vault: &VaultData,
) -> Result<()> {
    let tunnel_id = vault
        .admin_value("CF_TUNNEL_ID")
        .or_else(|| vault.admin_value("cf_tunnel_id"));
    hl_ingress::write_core_ingress(layout, manifest, tunnel_id)?;
    hl_ingress::write_dynamic(layout, manifest)?;
    hl_secrets::materialize_cf_dns_token(layout, vault)?;
    Ok(())
}

fn load_vault(layout: &PathLayout, identity: &VaultIdentity) -> Result<VaultData> {
    hl_secrets::load_vault(layout, identity).context("failed to decrypt the vault")
}

fn credentials(
    vault: &VaultData,
    repository_key: &str,
    password_key: &str,
) -> Result<BackupCredentials> {
    let repository = vault
        .admin_value(repository_key)
        .with_context(|| format!("admin vault key '{repository_key}' is missing"))?;
    let password = vault
        .admin_value(password_key)
        .with_context(|| format!("admin vault key '{password_key}' is missing"))?;
    Ok(BackupCredentials::new(repository, password)?)
}
