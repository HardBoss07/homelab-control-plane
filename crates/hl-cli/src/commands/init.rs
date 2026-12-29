mod preflight;
mod restic;

use anyhow::{Result, bail};
use hl_core::PathLayout;
use hl_secrets::VaultIdentity;
use hl_wizard::WizardEngine;

use crate::host_checks::{chown_homelab_root, is_root};
use crate::identity::{identity_exists, load_identity, plain_identity_path, save_identity};
use crate::prompts::Prompt;
use crate::service_activation;
use crate::util::{new_session_id, now_unix, read_manifest};
use crate::wizard;

pub use restic::{
    confirm_restic_password, init_restic_repo, preflight_restic_root, preflight_saved_restic,
    prompt_restic_repository, restic_repo_command,
};

/// Runs the guided node initialization flow and commits the manifest and vault.
pub async fn run(layout: &PathLayout, prompt: &mut dyn Prompt) -> Result<()> {
    if !prompt.is_interactive() {
        bail!(
            "non-interactive session: `hl-cli init` collects master key confirmations, \
             TOTP enrollment, and admin credentials, so it must run in a terminal"
        );
    }
    preflight::check_init_access(layout)?;
    if let Some(transaction) = crate::commands::session::offer_init_resume(layout, prompt)? {
        if let Some(repository) = transaction
            .session
            .node_data()
            .and_then(|data| data.restic_repository.as_deref())
        {
            preflight_saved_restic(layout, repository, false)?;
        }
        layout.ensure_base_dirs()?;
        let identity = ensure_identity(layout, prompt, true)?;
        let mut engine = WizardEngine::resume(layout.clone(), &transaction.path)?;
        wizard::drive(&mut engine, layout, prompt, None, false).await?;
        let report = engine.commit(&identity)?;
        for warning in &report.warnings {
            prompt.message(warning)?;
        }
        return finish(layout, &identity, prompt).await;
    }

    if layout.manifest_path().is_file() {
        bail!(
            "{} is already initialized; use `hl-cli add` to onboard stacks",
            layout.root().display()
        );
    }
    layout.ensure_base_dirs()?;
    if !is_root() {
        prompt.message(
            "Notice: Running without sudo. Automated system setup is disabled; you will be shown exact commands to run in a second terminal and verified at each step. Running 'sudo hl-cli init' is recommended on a fresh server.",
        )?;
    }

    let identity = ensure_identity(layout, prompt, false)?;
    let mut engine = WizardEngine::start_init(layout.clone(), new_session_id("init"), now_unix())?;
    wizard::drive(&mut engine, layout, prompt, None, false).await?;
    let report = engine.commit(&identity)?;
    for warning in &report.warnings {
        prompt.message(warning)?;
    }
    finish(layout, &identity, prompt).await
}

/// Loads a saved age identity when resuming; otherwise creates a fresh one.
pub fn ensure_identity(
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
    resumed: bool,
) -> Result<VaultIdentity> {
    if resumed && identity_exists(layout) {
        prompt.message("Reusing the age identity saved by a previous attempt.")?;
        return load_identity(layout);
    }
    let identity = hl_secrets::vault_identity();
    save_identity(layout, &identity)?;
    Ok(identity)
}

async fn finish(
    layout: &PathLayout,
    identity: &VaultIdentity,
    prompt: &mut dyn Prompt,
) -> Result<()> {
    let manifest = read_manifest(layout)?;
    let vault = hl_secrets::load_vault(layout, identity)?;
    hl_ingress::finalize_core_ingress(layout, &manifest, &vault)?;
    layout.ensure_acme_file()?;
    if is_root() {
        chown_homelab_root()?;
    }
    // Push the freshly committed manifest-derived ingress to Cloudflare.
    crate::commands::ingress_sync::sync(layout, &manifest, &vault, prompt, false).await?;
    crate::commands::ingress_sync::ensure_under_attack_exemption(&manifest, &vault, prompt).await?;

    prompt.message(&format!(
        "Node initialized. Vault recipient: {}",
        identity.recipient_string()
    ))?;
    prompt.message(&format!(
        "Identity key saved to {}. Back it up before adding secrets.",
        plain_identity_path(layout).display()
    ))?;
    service_activation::activate(layout, &manifest, &plain_identity_path(layout), prompt)
}
