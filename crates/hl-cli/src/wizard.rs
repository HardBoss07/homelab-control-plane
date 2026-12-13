use std::collections::BTreeMap;

use anyhow::Result;
use hl_core::PathLayout;
use hl_secrets::VaultData;
use hl_wizard::{
    StepOutcome, WizardEngine, WizardEvent, WizardStep, gates::REQUIRED_CLOUDFLARE_KEYS,
};

pub mod add;
pub mod init;
pub mod source;
pub mod tunnel;

/// TOTP issuer label shown in authenticator applications.
pub const TOTP_ISSUER: &str = "Homelab Control Plane";
/// TOTP account label shown in authenticator applications.
pub const TOTP_ACCOUNT: &str = "admin";

/// Answers every remaining step of a wizard session and journals each transition.
pub async fn drive(
    engine: &mut WizardEngine,
    layout: &PathLayout,
    prompt: &mut dyn PromptLike,
    vault: Option<&VaultData>,
) -> Result<()> {
    while let Some(step) = engine.session().current_step() {
        let event = next_event(engine, step, layout, prompt).await?;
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
) -> Result<WizardEvent> {
    if let Some(data) = engine.session().add_stack_data() {
        return add::next_event(step, data, layout, prompt);
    }
    let data = engine
        .session()
        .node_data()
        .ok_or_else(|| anyhow::anyhow!("node initialization data is missing"))?;
    init::next_event(step, prompt, layout, data).await
}

fn collect_cloudflare(prompt: &mut dyn PromptLike) -> Result<BTreeMap<String, String>> {
    prompt.message(
        "Public and Zero Trust routes need Cloudflare API credentials. \
         They are stored in the encrypted vault and verified during apply.",
    )?;
    let mut secrets = BTreeMap::new();
    for key in REQUIRED_CLOUDFLARE_KEYS {
        let value = prompt.password(key)?;
        secrets.insert(key.to_owned(), value.to_string());
    }
    Ok(secrets)
}
