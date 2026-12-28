use anyhow::{Context, Result};
use hl_core::PathLayout;
use hl_wizard::WizardEngine;

use super::vault::load_vault_optional;
use crate::identity::load_identity;
use crate::prompts::Prompt;
use crate::util::{new_session_id, now_unix, read_manifest};
use crate::wizard;

/// Warning shown when `hl-cli add` runs as root. Running as root creates
/// root-owned directories under the control plane root instead of leaving
/// them owned by the `homelab` service account.
pub const ROOT_EUID_WARNING: &str = "Running as root (euid 0) would create root-owned directories \
     under the control plane root. Re-run as the service account: \
     sudo -u homelab hl-cli add";

/// Refuses `hl-cli add` when the process runs as root, unless `allow_root` is set.
///
/// The euid check is injected so tests exercise both paths without root.
/// Production wiring passes `hl_core::host::process_is_root`.
pub fn ensure_not_root(
    prompt: &mut dyn Prompt,
    allow_root: bool,
    euid_is_root: impl Fn() -> bool,
) -> Result<()> {
    if !euid_is_root() {
        return Ok(());
    }
    prompt.message(ROOT_EUID_WARNING)?;
    if allow_root {
        return Ok(());
    }
    anyhow::bail!(
        "refusing to run as root; re-run with: sudo -u homelab hl-cli add \
         (or pass --allow-root to override this guard)"
    )
}

/// Runs the guided stack onboarding flow and commits the stack to the manifest and vault.
pub async fn run(layout: &PathLayout, prompt: &mut dyn Prompt) -> Result<()> {
    read_manifest(layout).context("initialize the node before adding a stack")?;
    let identity = load_identity(layout)?;
    let vault = load_vault_optional(layout)?;

    if let Some(session) = crate::commands::session::offer_resume(layout, prompt)? {
        let mut engine = WizardEngine::resume(layout.clone(), &session.path)?;
        wizard::drive(&mut engine, layout, prompt, Some(&vault), false).await?;
        engine.commit(&identity)?;
        // Re-read the committed manifest and vault so the ingress sync below
        // reflects the stack that was just written to disk.
        let manifest = read_manifest(layout)?;
        let vault = load_vault_optional(layout)?;
        crate::commands::ingress_sync::sync(layout, &manifest, &vault, prompt, true).await?;
        prompt.message(&format!(
            "Resumed and committed the '{}' stack.",
            engine.session().flow_label()
        ))?;
        return offer_apply(layout, prompt).await;
    }

    let mut engine =
        WizardEngine::start_add_stack(layout.clone(), new_session_id("add"), now_unix())?;
    wizard::drive(&mut engine, layout, prompt, Some(&vault), false).await?;
    engine.commit(&identity)?;
    // Re-read the committed manifest and vault so the ingress sync below
    // reflects the stack that was just written to disk.
    let manifest = read_manifest(layout)?;
    let vault = load_vault_optional(layout)?;
    crate::commands::ingress_sync::sync(layout, &manifest, &vault, prompt, true).await?;
    prompt.message("Stack committed to homelab.toml and the encrypted vault.")?;
    offer_apply(layout, prompt).await
}

/// Guidance shown after a stack starts for the first time.
pub const POST_DEPLOY_GUIDANCE: &str = "First start can take 1-2+ minutes while databases and applications initialize. \
     A temporary `502 Bad Gateway` is expected until the backend listens; Cloudflare \
     DNS and tunnel route propagation can also take several minutes. If a container \
     reports health=none, Docker has no HEALTHCHECK to confirm readiness; check the \
     container logs and the application URL directly.";

async fn offer_apply(layout: &PathLayout, prompt: &mut dyn Prompt) -> Result<()> {
    if !prompt.is_interactive() {
        prompt.message(
            "Non-interactive session: skipping the apply prompt. Run `hl-cli apply` to start or restart services.",
        )?;
        return Ok(());
    }
    if prompt.confirm_default(
        "Apply changes and start/restart affected services now?",
        true,
    )? {
        crate::commands::apply::run_apply(layout, prompt, false).await?;
        prompt.message(POST_DEPLOY_GUIDANCE)?;
    } else {
        prompt.message("Run `hl-cli apply` when you are ready to start or restart services.")?;
    }
    Ok(())
}
