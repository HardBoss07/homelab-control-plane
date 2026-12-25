use std::collections::BTreeMap;

use anyhow::Result;
use hl_core::PathLayout;
use hl_secrets::VaultData;
use hl_wizard::{
    StepOutcome, WizardEngine, WizardEvent, WizardStep, gates::REQUIRED_CLOUDFLARE_KEYS,
};

pub mod add;
pub mod init;
pub mod tunnel;

/// Re-exported from `hl-secrets` so every entry point shares one TOTP label.
pub use hl_secrets::{TOTP_ACCOUNT, TOTP_ISSUER};

/// Answers every remaining step of a wizard session and journals each transition.
pub async fn drive(
    engine: &mut WizardEngine,
    layout: &PathLayout,
    prompt: &mut dyn PromptLike,
    vault: Option<&VaultData>,
    allow_external_restic: bool,
) -> Result<()> {
    while let Some(step) = engine.session().current_step() {
        let event = next_event(engine, step, layout, prompt, allow_external_restic).await?;
        let outcome = engine.apply(event, vault)?;
        if outcome == StepOutcome::NeedsCloudflareCredentials {
            let secrets = collect_cloudflare(prompt)?;
            engine.apply(
                WizardEvent::CloudflareCredentials {
                    secrets,
                    verified: true,
                },
                vault,
            )?;
        }
    }
    Ok(())
}

/// Minimal prompt surface used by the wizard adapters.
pub use crate::prompts::Prompt as PromptLike;

async fn next_event(
    engine: &WizardEngine,
    step: WizardStep,
    layout: &PathLayout,
    prompt: &mut dyn PromptLike,
    allow_external_restic: bool,
) -> Result<WizardEvent> {
    if let Some(data) = engine.session().add_stack_data() {
        return add::next_event(step, data, layout, prompt);
    }
    let data = engine
        .session()
        .node_data()
        .ok_or_else(|| anyhow::anyhow!("node initialization data is missing"))?;
    init::next_event(step, prompt, layout, data, allow_external_restic).await
}

fn collect_cloudflare(prompt: &mut dyn PromptLike) -> Result<BTreeMap<String, String>> {
    prompt.message(
        "Public and Zero Trust routes need Cloudflare API credentials. \
         They are stored in the encrypted vault and verified during apply.",
    )?;
    let mut secrets = BTreeMap::new();
    for key in REQUIRED_CLOUDFLARE_KEYS {
        let label = tunnel::cloudflare_prompt_label(key);
        let value = prompt.password(&label)?;
        secrets.insert(key.to_owned(), value.to_string());
    }
    Ok(secrets)
}
