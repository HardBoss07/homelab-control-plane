use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context, Result};
use hl_core::{BuildMode, Exposure, PathLayout, SourceType, VolumeMapping};
use hl_inspect::InspectedSource;
use hl_wizard::{AddStackData, WizardEvent, WizardStep};

use crate::prompts::Prompt;
use crate::wizard::source;

/// Converts the current add-stack step into a wizard event after prompting the user.
pub fn next_event(
    step: WizardStep,
    data: &AddStackData,
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
) -> Result<WizardEvent> {
    match step {
        WizardStep::SourceSelection => source_selected(prompt),
        WizardStep::ServiceSelection => service_selected(data, layout, prompt),
        WizardStep::ExposureTier => exposure_selected(prompt),
        WizardStep::ScopedSecrets => scoped_secrets(data, layout, prompt),
        WizardStep::VolumeMapping => volume_mapping(data, layout, prompt),
        WizardStep::BackupHook => {
            let raw = prompt.text("Database dump pre-hook (blank to skip)", None)?;
            let hook = raw.trim();
            Ok(WizardEvent::BackupHookSelected {
                hook: (!hook.is_empty()).then(|| hook.to_owned()),
            })
        }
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

fn source_selected(prompt: &mut dyn Prompt) -> Result<WizardEvent> {
    let kinds = ["Git repository", "Vendored preset", "Container image"];
    let source_type = match pick(prompt, "Source type", &kinds)? {
        0 => SourceType::Git,
        1 => SourceType::Preset,
        _ => SourceType::Image,
    };
    let stack_name = prompt.text("Stack name", None)?;
    let location_label = match source_type {
        SourceType::Git => "Git repository URL",
        SourceType::Preset => "Preset name",
        SourceType::Image => "Container image reference",
    };
    let location = prompt.text(location_label, None)?;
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
    let inspected = source::inspected(data, layout)?;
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
        let raw = prompt.text(
            "Container port exposed by the selected service",
            Some("8080"),
        )?;
        return raw
            .trim()
            .parse::<u16>()
            .context("published port must be a number between 1 and 65535");
    }
    let options = ports.iter().map(u16::to_string).collect::<Vec<_>>();
    let index = prompt.select("Published container port", &options)?;
    Ok(ports.get(index).copied().unwrap_or(0))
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
        prompt.text("Subdomain (without the root domain)", None)?
    };
    Ok(WizardEvent::ExposureSelected {
        exposure,
        subdomain,
    })
}

fn scoped_secrets(
    data: &AddStackData,
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
) -> Result<WizardEvent> {
    let inspected = source::inspected(data, layout)?;
    let mut secrets = BTreeMap::new();
    for key in &inspected.env_keys {
        let value = prompt.password(&format!("Value for {key}"))?;
        secrets.insert(key.clone(), value.to_string());
    }

    if inspected.env_keys.is_empty() && prompt.confirm("Does this stack need secrets?")? {
        loop {
            let raw = prompt.text("Secret key or KEY=VALUE (blank to finish)", None)?;
            let raw = raw.trim();
            if raw.is_empty() {
                break;
            }
            let (key, inline_value) = match raw.split_once('=') {
                Some((key, value)) => (key.trim(), Some(value)),
                None => (raw, None),
            };
            if !crate::util::valid_secret_key(key) {
                prompt.message(
                    "Invalid secret key. Enter KEY then press Enter, or KEY=VALUE on one line.",
                )?;
                continue;
            }
            let value = match inline_value {
                Some(value) => value.to_owned(),
                None => prompt.password(&format!("Value for {key}"))?.to_string(),
            };
            secrets.insert(key.to_owned(), value);
        }
    }
    Ok(WizardEvent::SecretsProvided { secrets })
}

fn volume_mapping(
    data: &AddStackData,
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
) -> Result<WizardEvent> {
    let inspected = source::inspected(data, layout)?;
    let mut targets = BTreeSet::new();
    for service in &inspected.services {
        for target in &service.volume_targets {
            targets.insert(format!("{}:{target}", service.name));
        }
    }
    if targets.is_empty() {
        prompt.message("No volume mounts were discovered for this stack.")?;
        return Ok(WizardEvent::VolumesSelected {
            volumes: Vec::new(),
        });
    }

    let candidates = targets.into_iter().collect::<Vec<_>>();
    let chosen = prompt.multi_select("Persist these container paths", &candidates)?;
    let mut volumes = Vec::new();
    for index in chosen {
        let Some(candidate) = candidates.get(index) else {
            continue;
        };
        let Some((service, target)) = candidate.split_once(':') else {
            continue;
        };
        let uid = prompt_optional_u32(
            prompt,
            &format!("Optional UID for {service}:{target} (leave blank for default)"),
        )?;
        let gid = if uid.is_some() {
            prompt_optional_u32(
                prompt,
                &format!("Optional GID for {service}:{target} (leave blank for default)"),
            )?
        } else {
            None
        };
        volumes.push(VolumeMapping {
            container_service: service.to_owned(),
            container_path: target.to_owned(),
            host_subpath: host_subpath(target),
            uid,
            gid,
        });
    }
    Ok(WizardEvent::VolumesSelected { volumes })
}

fn prompt_optional_u32(prompt: &mut dyn Prompt, label: &str) -> Result<Option<u32>> {
    loop {
        let raw = prompt.text(label, None)?;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        match trimmed.parse::<u32>() {
            Ok(value) => return Ok(Some(value)),
            Err(_) => prompt.message("Please enter a valid non-negative integer or leave blank.")?,
        }
    }
}

fn host_subpath(container_path: &str) -> String {
    let cleaned = container_path.trim_matches('/').replace('/', "-");
    if cleaned.is_empty() {
        "data".to_owned()
    } else {
        cleaned
    }
}

fn pick(prompt: &mut dyn Prompt, label: &str, options: &[&str]) -> Result<usize> {
    let owned = options
        .iter()
        .map(|option| (*option).to_owned())
        .collect::<Vec<_>>();
    prompt.select(label, &owned)
}
