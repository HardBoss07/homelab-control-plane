use anyhow::{Result, bail};
use hl_core::PathLayout;
use hl_wizard::WizardEngine;

use crate::identity::{identity_exists, load_identity, save_identity};
use crate::prompts::Prompt;
use crate::util::{new_session_id, now_unix};
use crate::wizard;

/// Runs the guided node initialization flow and commits the manifest and vault.
pub fn run(layout: &PathLayout, prompt: &mut dyn Prompt) -> Result<()> {
    if layout.manifest_path().is_file() {
        bail!(
            "{} is already initialized; use `hl-cli add` to onboard stacks",
            layout.root().display()
        );
    }
    layout.ensure_base_dirs()?;

    let identity = if identity_exists(layout) {
        prompt.message("Reusing the age identity saved by a previous attempt.")?;
        load_identity(layout)?
    } else {
        let identity = hl_secrets::vault_identity();
        save_identity(layout, &identity)?;
        identity
    };

    let mut engine = WizardEngine::start_init(layout.clone(), new_session_id("init"), now_unix())?;
    wizard::drive(&mut engine, layout, prompt, None)?;
    engine.commit(&identity)?;

    prompt.message(&format!(
        "Node initialized. Vault recipient: {}",
        identity.recipient_string()
    ))?;
    prompt.message(&format!(
        "Identity key saved to {}. Back it up before adding secrets.",
        crate::identity::identity_path(layout).display()
    ))?;
    Ok(())
}
