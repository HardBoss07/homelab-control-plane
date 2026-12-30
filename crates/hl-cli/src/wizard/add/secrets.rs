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

use super::summary::{AddSummary, SecretStatus};

pub(super) fn scoped_secrets(
    data: &AddStackData,
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
    summary: &mut AddSummary,
) -> Result<WizardEvent> {
    summary.clear_secrets();
    let inspected = hl_wizard::inspected(data, layout)?;
    let mut secrets = BTreeMap::new();

    if data.source_type == Some(SourceType::Preset) {
        let location = data.location.as_deref().unwrap_or_default();
        let preset = find_preset(&layout.presets_dir(), location)?
            .with_context(|| format!("preset '{location}' was not found"))?;
        for spec in &preset.secrets {
            if let Some(value) = prompt_preset_secret(prompt, spec, summary)? {
                spec.insert_value(&mut secrets, value.as_str());
            }
        }
    } else {
        for key in &inspected.env_keys {
            let keys = vec![key.clone()];
            let label = format!("Value for {key}");
            let reject_subject = format!("value for {key}");
            let value =
                prompt_manual_secret(prompt, &label, &reject_subject, &keys, true, summary)?;
            if let Some(value) = value {
                secrets.insert(key.clone(), value.to_string());
            }
        }
    }

    prompt_custom_secrets(prompt, &mut secrets, summary)?;
    Ok(WizardEvent::SecretsProvided { secrets })
}

fn prompt_preset_secret(
    prompt: &mut dyn Prompt,
    spec: &PresetSecretSpec,
    summary: &mut AddSummary,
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
        let value = prompt_visible_value(prompt, spec)?;
        if value.is_some() {
            for key in spec.all_env_keys() {
                summary.record_secret(key, SecretStatus::Visible);
            }
        }
        return Ok(value);
    }
    prompt.message(&format!(
        "Secret: {} ({}) - {} [{requirement}]",
        spec.label, spec.env_key, spec.description
    ))?;
    let keys = spec.all_env_keys().map(str::to_owned).collect::<Vec<_>>();
    let label = format!("{} ({})", spec.label, spec.env_key);
    let reject_subject = format!("{} ({})", spec.label.to_ascii_lowercase(), spec.env_key);

    if spec.generatable {
        let question = format!("How should {} ({}) be set?", spec.label, spec.env_key);
        if spec.required {
            let options = vec![
                "Generate a strong random password".to_owned(),
                "Enter a value manually".to_owned(),
            ];
            return match prompt.select(&question, &options)? {
                0 => prompt_generated_secret(prompt, spec, &keys, summary),
                _ => prompt_manual_secret(prompt, &label, &reject_subject, &keys, true, summary),
            };
        }
        let options = vec![
            "Skip (leave unset)".to_owned(),
            "Generate a strong random password".to_owned(),
            "Enter a value manually".to_owned(),
        ];
        return match prompt.select(&question, &options)? {
            0 => Ok(None),
            1 => prompt_generated_secret(prompt, spec, &keys, summary),
            _ => prompt_manual_secret(prompt, &label, &reject_subject, &keys, false, summary),
        };
    }

    if spec.required {
        return prompt_manual_secret(prompt, &label, &reject_subject, &keys, true, summary);
    }
    let options = vec![
        "Skip (leave unset)".to_owned(),
        "Enter a value manually".to_owned(),
    ];
    let question = format!("How should {} ({}) be set?", spec.label, spec.env_key);
    match prompt.select(&question, &options)? {
        0 => Ok(None),
        _ => prompt_manual_secret(prompt, &label, &reject_subject, &keys, false, summary),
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
                prompt.reject(&format!(
                    "{} ({}) is required; enter a value to continue",
                    spec.label.to_ascii_lowercase(),
                    spec.env_key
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
    keys: &[String],
    summary: &mut AddSummary,
) -> Result<Option<Zeroizing<String>>> {
    let password = generate_preset_password();
    prompt.message(&format!(
        "This is your {} ({}). It is stored encrypted in the vault and is never printed.\nValue: [generated, stored encrypted]",
        spec.label, spec.env_key,
    ))?;
    for key in keys {
        summary.record_secret(key, SecretStatus::Generated);
    }
    Ok(Some(password))
}

fn prompt_manual_secret(
    prompt: &mut dyn Prompt,
    display_name: &str,
    reject_subject: &str,
    keys: &[String],
    required: bool,
    summary: &mut AddSummary,
) -> Result<Option<Zeroizing<String>>> {
    let password_label = format!("{display_name} (input hidden)");
    loop {
        let value = prompt.password(&password_label)?;
        if value.trim().is_empty() {
            if required {
                prompt.reject(&format!(
                    "{reject_subject} is required; enter a value to continue"
                ))?;
                continue;
            }
            return Ok(None);
        }
        if let Some(warning) = secret_strength_warning(&value) {
            prompt.message(&warning)?;
            for key in keys {
                summary.record_weak(key);
            }
        }
        for key in keys {
            summary.record_secret(key, SecretStatus::Entered);
        }
        return Ok(Some(value));
    }
}

fn prompt_custom_secrets(
    prompt: &mut dyn Prompt,
    secrets: &mut BTreeMap<String, String>,
    summary: &mut AddSummary,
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
            prompt.reject(
                "invalid secret key; use letters, digits, and underscores, starting with a letter or underscore",
            )?;
            continue;
        };
        let keys = vec![key.clone()];
        let label = format!("Custom secret ({key})");
        let reject_subject = format!("custom secret ({key})");
        let value = prompt_manual_secret(prompt, &label, &reject_subject, &keys, true, summary)?;
        if let Some(value) = value {
            secrets.insert(key, value.as_str().to_owned());
        }
    }
}
