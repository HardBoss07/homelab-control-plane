use anyhow::{Context, Result};
use hl_core::PathLayout;
use hl_secrets::VaultData;
use hl_wizard::WizardEngine;

use crate::identity::load_identity;
use crate::prompts::Prompt;
use crate::util::{new_session_id, now_unix, read_manifest};
use crate::wizard;

/// Runs the guided stack onboarding flow and commits the stack to the manifest and vault.
pub async fn run(layout: &PathLayout, prompt: &mut dyn Prompt) -> Result<()> {
    read_manifest(layout).context("initialize the node before adding a stack")?;
    let identity = load_identity(layout)?;
    let vault = load_vault(layout)?;

    if let Some(session) = crate::commands::session::offer_resume(layout, prompt)? {
        let mut engine = WizardEngine::resume(layout.clone(), &session.path)?;
        wizard::drive(&mut engine, layout, prompt, Some(&vault)).await?;
        engine.commit(&identity)?;
        prompt.message(&format!(
            "Resumed and committed the '{}' stack.",
            engine.session().flow_label()
        ))?;
        return Ok(());
    }

    let mut engine =
        WizardEngine::start_add_stack(layout.clone(), new_session_id("add"), now_unix())?;
    wizard::drive(&mut engine, layout, prompt, Some(&vault)).await?;
    engine.commit(&identity)?;
    prompt.message("Stack committed to homelab.toml and the encrypted vault.")?;
    Ok(())
}

fn load_vault(layout: &PathLayout) -> Result<VaultData> {
    if layout.vault_path().is_file() {
        let identity = load_identity(layout)?;
        Ok(hl_secrets::load_vault(layout, &identity)?)
    } else {
        Ok(VaultData::new())
    }
}
