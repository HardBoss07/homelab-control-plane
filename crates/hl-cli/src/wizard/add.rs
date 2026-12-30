use anyhow::{Context, Result};
use hl_core::{BuildMode, Exposure, PathLayout, SourceType};
use hl_inspect::InspectedSource;
use hl_wizard::{AddStackData, WizardEvent, WizardStep};

use crate::prompts::{Prompt, validators};

mod backup;
mod secrets;
mod summary;
mod volumes;
pub use backup::validate_backup_hook;
pub use summary::{AddSummary, confirm_group};

/// Converts the current add-stack step into a wizard event after prompting the user.
pub fn next_event(
    step: WizardStep,
    data: &AddStackData,
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
) -> Result<WizardEvent> {
    let mut summary = AddSummary::default();
    next_event_with_summary(step, data, layout, prompt, &mut summary)
}

pub(crate) fn next_event_with_summary(
    step: WizardStep,
    data: &AddStackData,
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
    summary: &mut AddSummary,
) -> Result<WizardEvent> {
    match step {
        WizardStep::SourceSelection => source_selected(prompt, layout),
        WizardStep::ServiceSelection => service_selected(data, layout, prompt),
        WizardStep::ExposureTier => exposure_selected(prompt),
        WizardStep::ScopedSecrets => secrets::scoped_secrets(data, layout, prompt, summary),
        WizardStep::VolumeMapping => volumes::volume_mapping(data, layout, prompt),
        WizardStep::BackupHook => backup::backup_hook_selected(data, layout, prompt),
        WizardStep::DeploymentOptions => {
            let branch = if data.source_type == Some(SourceType::Git) {
                let raw = prompt.text("Git branch", Some("main"))?;
                let branch = raw.trim();
                Some((if branch.is_empty() { "main" } else { branch }).to_owned())
            } else {
                None
            };
            let auto_deploy = prompt.confirm("Deploy automatically on webhook pushes?")?;
            Ok(WizardEvent::DeploymentSelected {
                auto_deploy,
                branch,
            })
        }
        other => anyhow::bail!("step {} does not belong to stack onboarding", other.label()),
    }
}

fn source_selected(prompt: &mut dyn Prompt, layout: &PathLayout) -> Result<WizardEvent> {
    let kinds = ["Git repository", "Vendored preset", "Container image"];
    let source_type = match pick(prompt, "Source type", &kinds)? {
        0 => SourceType::Git,
        1 => SourceType::Preset,
        _ => SourceType::Image,
    };
    let (stack_name, location) = match source_type {
        SourceType::Preset => {
            let entries = hl_inspect::preset_catalog(&layout.presets_dir())?;
            prompt.message(&hl_inspect::format_preset_list(&entries))?;
            let names = entries
                .iter()
                .map(|entry| entry.name.clone())
                .collect::<Vec<_>>();
            let index = prompt.select("Preset", &names)?;
            let preset = names
                .get(index)
                .cloned()
                .context("selected preset was not in the preset catalog")?;
            loop {
                let raw = prompt.prefilled_text("Stack name", &preset)?;
                let stack_name = if raw.trim().is_empty() {
                    preset.clone()
                } else {
                    raw.trim().to_owned()
                };
                match validators::stack_name(&stack_name) {
                    Ok(()) => break (stack_name, preset),
                    Err(message) => prompt.reject(&message)?,
                }
            }
        }
        SourceType::Git => {
            let stack_name = prompt.text_input(
                "Stack name",
                None,
                Some("nextcloud"),
                Some(validators::stack_name),
            )?;
            let location = prompt.text_input(
                "Git repository URL",
                None,
                Some("https://github.com/acme/app"),
                Some(validators::git_https_url),
            )?;
            (stack_name, location)
        }
        SourceType::Image => {
            let stack_name = prompt.text_input(
                "Stack name",
                None,
                Some("nextcloud"),
                Some(validators::stack_name),
            )?;
            let location = prompt.text_input(
                "Container image",
                None,
                Some("nginx:latest"),
                Some(validators::nonempty),
            )?;
            (stack_name, location.trim().to_owned())
        }
    };
    let build_mode = match source_type {
        SourceType::Git => {
            let modes = ["Build and push to ghcr.io", "Build locally on the node"];
            match pick(prompt, "Build mode", &modes)? {
                0 => BuildMode::Ghcr,
                _ => BuildMode::Local,
            }
        }
        SourceType::Preset | SourceType::Image => BuildMode::Image,
    };
    Ok(WizardEvent::SourceSelected {
        stack_name,
        source_type,
        location,
        build_mode,
    })
}

fn service_selected(
    data: &AddStackData,
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
) -> Result<WizardEvent> {
    let inspected = hl_wizard::inspected(data, layout)?;
    let names: Vec<String> = inspected
        .services
        .iter()
        .map(|service| service.name.clone())
        .collect();
    let selected = prompt.multi_select("Services to deploy", &names)?;
    let services = selected
        .into_iter()
        .filter_map(|index| names.get(index).cloned())
        .collect::<Vec<_>>();
    let published_port = choose_port(&inspected, prompt)?;
    Ok(WizardEvent::ServicesSelected {
        inspected,
        services,
        published_port,
    })
}

fn choose_port(inspected: &InspectedSource, prompt: &mut dyn Prompt) -> Result<u16> {
    let ports = inspected.all_ports();
    if ports.is_empty() {
        prompt.message(
            "No container port was declared. Enter a customizable port (default 8080); \
             it only sets the Traefik backend target, not the container.",
        )?;
        let raw = prompt.text_input(
            "Internal container port",
            Some("8080"),
            None,
            Some(validators::port),
        )?;
        return raw
            .trim()
            .parse::<u16>()
            .context("port must be a number between 1 and 65535");
    }
    let kind = if ports.len() == 1 {
        "one fixed port from the inspected source (not customizable here)"
    } else {
        "recommended ports from the inspected source; choose one"
    };
    prompt.message(&format!(
        "Discovered container port: {kind}. It only sets the Traefik backend \
         target; it does not reconfigure the container."
    ))?;
    let options = ports.iter().map(u16::to_string).collect::<Vec<_>>();
    let index = prompt.select(
        "Internal container port (behind Traefik on proxy-net, no host port conflict)",
        &options,
    )?;
    ports
        .get(index)
        .copied()
        .context("selected port disappeared from the inspected source")
}

fn exposure_selected(prompt: &mut dyn Prompt) -> Result<WizardEvent> {
    let tiers = [
        "public (Cloudflare Tunnel)",
        "zero-trust (Cloudflare Access)",
        "tailscale (mesh only)",
        "internal (no route)",
    ];
    let exposure = match pick(prompt, "Exposure tier", &tiers)? {
        0 => Exposure::Public,
        1 => Exposure::ZeroTrust,
        2 => Exposure::Tailscale,
        _ => Exposure::Internal,
    };
    let subdomain = if exposure == Exposure::Internal {
        String::new()
    } else {
        prompt.text_input(
            "Subdomain without root domain",
            None,
            Some("media"),
            Some(validators::subdomain),
        )?
    };
    Ok(WizardEvent::ExposureSelected {
        exposure,
        subdomain,
    })
}

fn pick(prompt: &mut dyn Prompt, label: &str, options: &[&str]) -> Result<usize> {
    let owned = options
        .iter()
        .map(|option| (*option).to_owned())
        .collect::<Vec<_>>();
    prompt.select(label, &owned)
}
