//! Preset-aware secret collection with masked input and random generation.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use hl_core::{PathLayout, SourceType};
use hl_inspect::{
    PresetSecretSpec, find_preset, generate_preset_password, secret_strength_warning,
};
use hl_wizard::{AddStackData, WizardEvent};
use zeroize::Zeroizing;

use crate::prompts::{Prompt, validators};
use crate::util::parse_custom_secret_key;

pub(super) fn scoped_secrets(
    data: &AddStackData,
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
) -> Result<WizardEvent> {
    let inspected = hl_wizard::inspected(data, layout)?;
    let mut secrets = BTreeMap::new();

    if data.source_type == Some(SourceType::Preset) {
        let location = data.location.as_deref().unwrap_or_default();
        let preset = find_preset(&layout.presets_dir(), location)?
            .with_context(|| format!("preset '{location}' was not found"))?;
        for spec in &preset.secrets {
            if let Some(value) = prompt_preset_secret(prompt, spec)? {
                spec.insert_value(&mut secrets, value.as_str());
            }
        }
    } else {
        for key in &inspected.env_keys {
            let value = prompt.password(&format!("Value for {key} (input hidden)"))?;
            secrets.insert(key.clone(), value.to_string());
        }
    }

    while prompt.confirm("Add an additional custom secret?")? {
        prompt_custom_secret(prompt, &mut secrets)?;
    }
    Ok(WizardEvent::SecretsProvided { secrets })
}

fn prompt_preset_secret(
    prompt: &mut dyn Prompt,
    spec: &PresetSecretSpec,
) -> Result<Option<Zeroizing<String>>> {
    let requirement = if spec.required {
        "required"
    } else {
        "optional"
    };
    if !spec.masked {
        let kind = if spec.default_value.is_some() {
            "Setting"
        } else {
            "Value"
        };
        prompt.message(&format!(
            "{kind}: {} ({}) - {} [{requirement}]",
            spec.label, spec.env_key, spec.description
        ))?;
        return prompt_visible_value(prompt, spec);
    }
    prompt.message(&format!(
        "Secret: {} ({}) - {} [{requirement}]",
        spec.label, spec.env_key, spec.description
    ))?;

    if spec.generatable {
        let label = format!("How should {} ({}) be set?", spec.label, spec.env_key);
        if spec.required {
            let options = vec![
                "Generate a strong random password".to_owned(),
                "Enter a value manually".to_owned(),
            ];
            return match prompt.select(&label, &options)? {
                0 => prompt_generated_secret(prompt, spec),
                _ => prompt_manual_secret(prompt, &spec.label, &spec.env_key, true),
            };
        }
        let options = vec![
            "Skip (leave unset)".to_owned(),
            "Generate a strong random password".to_owned(),
            "Enter a value manually".to_owned(),
        ];
        return match prompt.select(&label, &options)? {
            0 => Ok(None),
            1 => prompt_generated_secret(prompt, spec),
            _ => prompt_manual_secret(prompt, &spec.label, &spec.env_key, false),
        };
    }

    if spec.required {
        return prompt_manual_secret(prompt, &spec.label, &spec.env_key, true);
    }
    let options = vec![
        "Skip (leave unset)".to_owned(),
        "Enter a value manually".to_owned(),
    ];
    let label = format!("How should {} ({}) be set?", spec.label, spec.env_key);
    match prompt.select(&label, &options)? {
        0 => Ok(None),
        _ => prompt_manual_secret(prompt, &spec.label, &spec.env_key, false),
    }
}

fn prompt_visible_value(
    prompt: &mut dyn Prompt,
    spec: &PresetSecretSpec,
) -> Result<Option<Zeroizing<String>>> {
    let label = format!("{} ({})", spec.label, spec.env_key);
    loop {
        let raw = prompt.text(&label, spec.default_value.as_deref())?;
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            if let Some(default) = &spec.default_value {
                return Ok(Some(Zeroizing::new(default.clone())));
            }
            if spec.required {
                prompt.message(&format!(
                    "{} ({}) is required. Enter a value to continue.",
                    spec.label, spec.env_key
                ))?;
                continue;
            }
            return Ok(None);
        }
        return Ok(Some(Zeroizing::new(trimmed.to_owned())));
    }
}

fn prompt_generated_secret(
    prompt: &mut dyn Prompt,
    spec: &PresetSecretSpec,
) -> Result<Option<Zeroizing<String>>> {
    loop {
        let password = generate_preset_password();
        prompt.message(&format!(
            "This is your {} ({}). It is stored encrypted in the vault and is never printed.\nValue: [generated, stored encrypted]",
            spec.label,
            spec.env_key,
        ))?;
        if prompt.confirm_default(
            "Use this generated password (Yes = accept, No = regenerate or enter manually)",
            true,
        )? {
            return Ok(Some(password));
        }
        let options = vec![
            "Regenerate a strong random password".to_owned(),
            "Enter a value manually".to_owned(),
        ];
        if prompt.select("Password has not been saved yet", &options)? == 0 {
            continue;
        }
        return prompt_manual_secret(prompt, &spec.label, &spec.env_key, spec.required);
    }
}

fn prompt_manual_secret(
    prompt: &mut dyn Prompt,
    label: &str,
    env_key: &str,
    required: bool,
) -> Result<Option<Zeroizing<String>>> {
    loop {
        let value = prompt.password(&format!("{label} ({env_key})"))?;
        if value.trim().is_empty() {
            if required {
                prompt.message(&format!(
                    "{label} ({env_key}) is required. Enter a value to continue."
                ))?;
                continue;
            }
            return Ok(None);
        }
        if let Some(warning) = secret_strength_warning(&value) {
            prompt.message(&warning)?;
            if !prompt
                .confirm_default(&format!("Use this weak value for {env_key} anyway?"), false)?
            {
                continue;
            }
        }
        return Ok(Some(value));
    }
}

fn prompt_custom_secret(
    prompt: &mut dyn Prompt,
    secrets: &mut BTreeMap<String, String>,
) -> Result<()> {
    loop {
        let raw = prompt.text_input(
            "Custom secret key",
            None,
            Some("API_KEY"),
            Some(validators::optional_secret_key),
        )?;
        if raw.trim().is_empty() {
            return Ok(());
        }
        let Some(key) = parse_custom_secret_key(&raw) else {
            prompt.message(
                "Invalid secret key. Use letters, digits, and underscores, starting with a letter or underscore.",
            )?;
            continue;
        };
        if let Some(value) = prompt_manual_secret(prompt, "Custom secret", &key, true)? {
            secrets.insert(key, value.as_str().to_owned());
        }
        return Ok(());
    }
}
