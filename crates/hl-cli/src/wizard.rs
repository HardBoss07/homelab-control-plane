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
    if engine.session().add_stack_data().is_some() {
        return drive_add_stack(engine, layout, prompt, vault).await;
    }
    while let Some(step) = engine.session().current_step() {
        if init_step_needs_cloudflare(step)
            && engine
                .session()
                .node_data()
                .is_some_and(|data| !has_cloudflare_credentials(data))
        {
            prompt.message(
                "Cloudflare credentials were not restored from the saved session; \
                 enter them again before continuing.",
            )?;
            let secrets = tunnel::collect_cloudflare(prompt).await?;
            engine.set_cloudflare_credentials(secrets)?;
            continue;
        }
        if init_step_needs_tunnel_credentials(step)
            && engine
                .session()
                .node_data()
                .is_some_and(|data| data.tunnel_credentials.is_none())
        {
            prompt.message(
                "Cloudflare Tunnel credentials were not restored from the saved session; \
                 enter them again before continuing.",
            )?;
            let expected_tunnel_id = engine
                .session()
                .node_data()
                .and_then(|data| data.tunnel_id.as_deref())
                .filter(|id| !id.trim().is_empty());
            let credentials = collect_tunnel_credentials(prompt, expected_tunnel_id)?;
            engine.set_tunnel_credentials(credentials)?;
            continue;
        }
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

async fn drive_add_stack(
    engine: &mut WizardEngine,
    layout: &PathLayout,
    prompt: &mut dyn PromptLike,
    vault: Option<&VaultData>,
) -> Result<()> {
    let mut summary = add::AddSummary::default();
    while let Some(first) = engine.session().current_step() {
        let end = add_group_end(first);
        let summary_before = summary.clone();
        let mut simulated = engine.session().clone();
        let mut events = Vec::new();
        let mut current = first;
        loop {
            let data = simulated
                .add_stack_data()
                .ok_or_else(|| anyhow::anyhow!("stack onboarding data is missing"))?;
            let event = add::next_event_with_summary(current, data, layout, prompt, &mut summary)?;
            let outcome = simulated.apply_event(event.clone(), vault)?;
            events.push(event);
            if outcome == StepOutcome::NeedsCloudflareCredentials {
                let secrets = collect_cloudflare(prompt)?;
                let credentials = WizardEvent::CloudflareCredentials {
                    secrets,
                    verified: true,
                };
                simulated.apply_event(credentials.clone(), vault)?;
                events.push(credentials);
            }
            if current == end {
                break;
            }
            let Some(next) = simulated.current_step() else {
                break;
            };
            if add_group_end(next) != end {
                break;
            }
            current = next;
        }
        let data = simulated
            .add_stack_data()
            .ok_or_else(|| anyhow::anyhow!("stack onboarding data is missing"))?;
        if !add::confirm_group(end, data, &summary, prompt)? {
            summary = summary_before;
            continue;
        }
        for event in events {
            engine.apply(event, vault)?;
        }
    }
    Ok(())
}

fn add_group_end(step: WizardStep) -> WizardStep {
    match step {
        WizardStep::SourceSelection | WizardStep::ServiceSelection => WizardStep::ServiceSelection,
        WizardStep::ExposureTier => WizardStep::ExposureTier,
        WizardStep::ScopedSecrets => WizardStep::ScopedSecrets,
        WizardStep::VolumeMapping | WizardStep::BackupHook => WizardStep::BackupHook,
        WizardStep::DeploymentOptions => WizardStep::DeploymentOptions,
        other => other,
    }
}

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

fn init_step_needs_cloudflare(step: WizardStep) -> bool {
    matches!(
        step,
        WizardStep::TunnelSetup
            | WizardStep::TotpEnrollment
            | WizardStep::AdminCredentials
            | WizardStep::AccessEmails
    )
}

fn init_step_needs_tunnel_credentials(step: WizardStep) -> bool {
    matches!(
        step,
        WizardStep::TotpEnrollment | WizardStep::AdminCredentials | WizardStep::AccessEmails
    )
}

fn collect_tunnel_credentials(
    prompt: &mut dyn PromptLike,
    expected_tunnel_id: Option<&str>,
) -> Result<zeroize::Zeroizing<String>> {
    loop {
        let pasted =
            prompt.password("Paste tunnel credentials JSON or connector token (input hidden)")?;
        let credentials = match tunnel::parse_credentials_input(&pasted) {
            Ok(credentials) => credentials,
            Err(error) => {
                prompt.reject(&error.to_string())?;
                continue;
            }
        };
        if let Some(tunnel_id) = expected_tunnel_id
            && let Err(error) = tunnel::validate_tunnel_id_match(&credentials, tunnel_id)
        {
            prompt.reject(&error.to_string())?;
            continue;
        }
        return Ok(credentials);
    }
}

fn has_cloudflare_credentials(data: &hl_wizard::NodeInitData) -> bool {
    [
        hl_core::DEFAULT_CF_API_TOKEN_KEY,
        hl_core::DEFAULT_CF_ACCOUNT_ID_KEY,
        hl_core::DEFAULT_CF_ZONE_ID_KEY,
    ]
    .iter()
    .all(|key| {
        data.cloudflare_credentials
            .get(*key)
            .is_some_and(|value| !value.trim().is_empty())
    })
}

fn collect_cloudflare(prompt: &mut dyn PromptLike) -> Result<BTreeMap<String, String>> {
    prompt.message(
        "Public and Zero Trust routes need Cloudflare API credentials. \
         They are stored in the encrypted vault and verified during apply.",
    )?;
    let mut secrets = BTreeMap::new();
    for key in REQUIRED_CLOUDFLARE_KEYS {
        let label = format!("{} (input hidden)", tunnel::cloudflare_prompt_label(key));
        let value = prompt.password(&label)?;
        secrets.insert(key.to_owned(), value.to_string());
    }
    Ok(secrets)
}
