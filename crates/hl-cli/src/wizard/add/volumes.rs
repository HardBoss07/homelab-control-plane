use std::collections::BTreeSet;

use anyhow::Result;
use hl_core::{PathLayout, SourceType, VolumeMapping};
use hl_wizard::{AddStackData, WizardEvent};

use crate::prompts::Prompt;

pub(super) fn volume_mapping(
    data: &AddStackData,
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
) -> Result<WizardEvent> {
    let inspected = hl_wizard::inspected(data, layout)?;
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
        let (default_uid, default_gid) = volume_defaults(data, layout, &inspected, service, target);
        let default_note = if default_uid.is_some() {
            "Press Enter to keep the preset default or clear to omit."
        } else {
            "Leave blank to omit the ownership mapping."
        };
        prompt.message(&format!(
            "Ownership for {service}:{target}: 33 = www-data (web), 999 = mysql \
             (database), 1000 = regular user. {default_note}"
        ))?;
        let uid = prompt_optional_u32(
            prompt,
            &format!("UID for {service}:{target} {}", default_hint(default_uid)),
            default_uid,
        )?;
        let gid = if uid.is_some() {
            prompt_optional_u32(
                prompt,
                &format!("GID for {service}:{target} {}", default_hint(default_gid)),
                default_gid,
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

fn volume_defaults(
    data: &AddStackData,
    layout: &PathLayout,
    inspected: &hl_inspect::InspectedSource,
    service: &str,
    target: &str,
) -> (Option<u32>, Option<u32>) {
    if data.source_type == Some(SourceType::Preset)
        && let Some(location) = data.location.as_deref()
        && let Ok(Some(preset)) = hl_inspect::find_preset(&layout.presets_dir(), location)
        && let Some(volume) = preset.volumes.iter().find(|volume| {
            volume.container_path == target
                && volume
                    .service
                    .as_deref()
                    .unwrap_or_else(|| preset.service_name())
                    == service
        })
    {
        return (volume.uid, volume.gid);
    }
    let user = inspected
        .services
        .iter()
        .find(|item| item.name == service)
        .and_then(|info| info.user);
    match user {
        Some(user) => (Some(user.uid), user.gid),
        None => (None, None),
    }
}

fn default_hint(default: Option<u32>) -> &'static str {
    if default.is_some() {
        "(Enter=default, clear=omit)"
    } else {
        "(blank omits)"
    }
}

fn prompt_optional_u32(
    prompt: &mut dyn Prompt,
    label: &str,
    default: Option<u32>,
) -> Result<Option<u32>> {
    let default_text = default.map(|value| value.to_string());
    loop {
        let raw = prompt.text(label, default_text.as_deref())?;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        match trimmed.parse::<u32>() {
            Ok(value) => return Ok(Some(value)),
            Err(_) => {
                prompt.message("Please enter a valid non-negative integer or leave blank.")?
            }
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
