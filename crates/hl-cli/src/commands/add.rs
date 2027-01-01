use anyhow::{Context, Result};
use hl_core::PathLayout;
use hl_wizard::WizardEngine;

use super::vault::load_vault_optional;
use crate::identity::load_identity;
use crate::prompts::Prompt;
use crate::util::{new_session_id, now_unix, read_manifest};
use crate::wizard;

pub use crate::root_guard::ROOT_EUID_WARNING;

/// Refuses `hl-cli add` when the process runs as root, unless `allow_root` is set.
///
/// The shared guard owns the warning and refusal logic; the euid check stays
/// injected so tests exercise both paths without root.
pub fn ensure_not_root(
    prompt: &mut dyn Prompt,
    allow_root: bool,
    euid_is_root: impl Fn() -> bool,
) -> Result<()> {
    crate::root_guard::ensure_not_root(prompt, "add", allow_root, euid_is_root)
}

/// Runs the guided stack onboarding flow and commits the stack to the manifest and vault.
///
/// The Cloudflare ingress sync runs once inside `hl-cli apply`, not here, so
/// committed stacks sync exactly once at the canonical apply step.
pub async fn run(layout: &PathLayout, prompt: &mut dyn Prompt) -> Result<()> {
    read_manifest(layout).context("initialize the node before adding a stack")?;
    let identity = load_identity(layout)?;
    let vault = load_vault_optional(layout)?;

    if let Some(session) = crate::commands::session::offer_resume(layout, prompt)? {
        let mut engine = WizardEngine::resume(layout.clone(), &session.path)?;
        wizard::drive(&mut engine, layout, prompt, Some(&vault), false).await?;
        let report = engine.commit(&identity)?;
        for warning in &report.warnings {
            prompt.message(warning)?;
        }
        prompt.message(&format!(
            "Resumed and committed the '{}' stack.",
            engine.session().flow_label()
        ))?;
        return offer_apply(layout, prompt).await;
    }

    let mut engine =
        WizardEngine::start_add_stack(layout.clone(), new_session_id("add"), now_unix())?;
    wizard::drive(&mut engine, layout, prompt, Some(&vault), false).await?;
    let report = engine.commit(&identity)?;
    for warning in &report.warnings {
        prompt.message(warning)?;
    }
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
