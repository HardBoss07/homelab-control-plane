//! Reusable metadata catalog for vendored service presets.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use hl_core::Exposure;
use serde::{Deserialize, Serialize};

use super::{Preset, PresetEnvTemplate};
use crate::error::{InspectError, InspectResult};

/// One secret variable required or accepted by a vendored preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetSecretSpec {
    /// Primary environment variable name stored in the stack `.env`.
    pub env_key: String,
    /// Friendly human-readable label shown in prompts and the web console.
    pub label: String,
    /// Short explanation of what the secret protects.
    #[serde(default)]
    pub description: String,
    /// True when the preset expects this value for a working deployment.
    #[serde(default = "default_true")]
    pub required: bool,
    /// True when a strong random value can be generated safely.
    #[serde(default = "default_true")]
    pub generatable: bool,
    /// Additional environment keys that receive the same value.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alias_env_keys: Vec<String>,
}

impl PresetSecretSpec {
    /// Stores the value under the primary key and every alias key.
    pub fn insert_value(&self, secrets: &mut BTreeMap<String, String>, value: &str) {
        secrets.insert(self.env_key.clone(), value.to_owned());
        for alias in &self.alias_env_keys {
            secrets.insert(alias.clone(), value.to_owned());
        }
    }

    /// Iterates over the primary key followed by every alias key.
    pub fn all_env_keys(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.env_key.as_str()).chain(self.alias_env_keys.iter().map(String::as_str))
    }
}

/// One persistent path binding declared by a preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetPath {
    pub service: String,
    pub host_subpath: String,
    pub container_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gid: Option<u32>,
}

/// Serializable preset metadata shared by the CLI wizard and the web API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetCatalogEntry {
    pub name: String,
    pub description: String,
    pub image: String,
    pub services: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended_exposure: Option<Exposure>,
    pub persistent_paths: Vec<PresetPath>,
    pub secrets: Vec<PresetSecretSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_hook: Option<String>,
}

impl Preset {
    /// Builds the serializable catalog entry for this preset.
    #[must_use]
    pub fn catalog_entry(&self) -> PresetCatalogEntry {
        let primary = self.service_name();
        let mut services = vec![primary.to_owned()];
        for volume in &self.volumes {
            if let Some(service) = volume.service.as_deref()
                && !services.iter().any(|existing| existing == service)
            {
                services.push(service.to_owned());
            }
        }
        let persistent_paths = self
            .volumes
            .iter()
            .map(|volume| PresetPath {
                service: volume.service.clone().unwrap_or_else(|| primary.to_owned()),
                host_subpath: volume.host_subpath.clone(),
                container_path: volume.container_path.clone(),
                uid: volume.uid,
                gid: volume.gid,
            })
            .collect();
        PresetCatalogEntry {
            name: self.name.clone(),
            description: self.description.clone().unwrap_or_default(),
            image: self.image.clone(),
            services,
            default_port: self.ports.first().copied(),
            recommended_exposure: self.recommended_exposure,
            persistent_paths,
            secrets: self.secrets.clone(),
            backup_hook: self.backup_hook.clone(),
        }
    }
}

/// Returns the metadata catalog for every built-in preset.
#[must_use]
pub fn builtin_preset_catalog() -> Vec<PresetCatalogEntry> {
    super::builtin_presets()
        .iter()
        .map(Preset::catalog_entry)
        .collect()
}

/// Loads the merged built-in and custom preset catalog as metadata entries.
pub fn preset_catalog(presets_dir: &Path) -> InspectResult<Vec<PresetCatalogEntry>> {
    Ok(super::load_all_presets(presets_dir)?
        .iter()
        .map(Preset::catalog_entry)
        .collect())
}

/// Looks up one preset catalog entry by name.
pub fn find_preset_entry(
    presets_dir: &Path,
    name: &str,
) -> InspectResult<Option<PresetCatalogEntry>> {
    Ok(preset_catalog(presets_dir)?
        .into_iter()
        .find(|entry| entry.name == name))
}

/// Formats the preset catalog as a readable terminal list.
#[must_use]
pub fn format_preset_list(entries: &[PresetCatalogEntry]) -> String {
    let mut output = String::from("Available vendored presets:");
    for entry in entries {
        let port = entry
            .default_port
            .map(|port| port.to_string())
            .unwrap_or_else(|| "unset".to_owned());
        let services = entry.services.join(", ");
        output.push_str(&format!(
            "\n  {}: {}\n    port {port}; services: {services}; secrets: {}",
            entry.name,
            entry.description,
            entry.secrets.len()
        ));
        if let Some(exposure) = entry.recommended_exposure {
            output.push_str("; recommended exposure: ");
            output.push_str(exposure_label(exposure));
        }
    }
    output
}

fn exposure_label(exposure: Exposure) -> &'static str {
    match exposure {
        Exposure::Public => "public",
        Exposure::ZeroTrust => "zero-trust",
        Exposure::Tailscale => "tailscale",
        Exposure::Internal => "internal",
    }
}

pub(super) fn validate_preset_secrets(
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

fn default_true() -> bool {
    true
}
