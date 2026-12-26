//! Preset metadata validation shared by catalog and custom TOML loading.

use std::collections::BTreeSet;

use super::PresetSecretSpec;
use crate::error::{InspectError, InspectResult};
use crate::presets::PresetEnvTemplate;

pub(crate) fn validate_preset_secrets(
    preset_name: &str,
    secrets: &[PresetSecretSpec],
    env_templates: &[PresetEnvTemplate],
) -> InspectResult<()> {
    let mut template_keys = BTreeSet::new();
    let mut template_pairs = BTreeSet::new();
    for template in env_templates {
        if !hl_core::validation::is_valid_env_key(&template.key) {
            return Err(InspectError::InvalidPreset(format!(
                "preset '{preset_name}' declares invalid env template key '{}'",
                template.key
            )));
        }
        template_keys.insert(template.key.as_str());
        if !template_pairs.insert((template.key.as_str(), template.service.as_deref())) {
            return Err(InspectError::InvalidPreset(format!(
                "preset '{preset_name}' declares env template '{}' more than once for the same service",
                template.key
            )));
        }
    }
    let mut secret_keys = BTreeSet::new();
    for spec in secrets {
        if spec.label.trim().is_empty() {
            return Err(InspectError::InvalidPreset(format!(
                "preset '{preset_name}' secret '{}' has an empty label",
                spec.env_key
            )));
        }
        if spec.description.trim().is_empty() {
            return Err(InspectError::InvalidPreset(format!(
                "preset '{preset_name}' secret '{}' has an empty description",
                spec.env_key
            )));
        }
        if spec
            .default_value
            .as_deref()
            .is_some_and(|value| value.trim().is_empty())
        {
            return Err(InspectError::InvalidPreset(format!(
                "preset '{preset_name}' secret '{}' has an empty default value",
                spec.env_key
            )));
        }
        if spec
            .alias_env_keys
            .iter()
            .any(|alias| alias == &spec.env_key)
        {
            return Err(InspectError::InvalidPreset(format!(
                "preset '{preset_name}' secret '{}' aliases itself",
                spec.env_key
            )));
        }
        for key in spec.all_env_keys() {
            if !hl_core::validation::is_valid_env_key(key) {
                return Err(InspectError::InvalidPreset(format!(
                    "preset '{preset_name}' declares invalid secret key '{key}'"
                )));
            }
            if template_keys.contains(key) {
                return Err(InspectError::InvalidPreset(format!(
                    "preset '{preset_name}' secret key '{key}' collides with an env template"
                )));
            }
            if !secret_keys.insert(key) {
                return Err(InspectError::InvalidPreset(format!(
                    "preset '{preset_name}' declares secret key '{key}' more than once"
                )));
            }
        }
    }
    Ok(())
}
