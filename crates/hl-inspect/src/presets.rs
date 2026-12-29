use std::path::{Path, PathBuf};

use hl_core::Exposure;
use serde::{Deserialize, Serialize};

use crate::error::{InspectError, InspectResult};
use crate::model::{InspectedSource, ServiceInfo, SourceStrategy};
use crate::pinning::ImageTrack;

/// Host subpath to container path binding defined by a preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetVolume {
    pub host_subpath: String,
    pub container_path: String,
    /// Compose service that owns the binding; defaults to the preset service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    /// Container image repository for a companion service volume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// Dynamic stable-track policy for the companion image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_track: Option<ImageTrack>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gid: Option<u32>,
}

/// Reverse-proxy environment variable template declared by a preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetEnvTemplate {
    pub key: String,
    pub template: String,
    /// Compose service that receives the variable; defaults to the preset service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
}

/// Reusable blueprint for a vendored service or container image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Image repository or explicit reference. Built-in presets store a bare
    /// repository plus `image_track` so the resolver pins a stable tag.
    pub image: String,
    /// Dynamic stable-track policy for the primary preset image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_track: Option<ImageTrack>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ports: Vec<u16>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volumes: Vec<PresetVolume>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env_templates: Vec<PresetEnvTemplate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_hook: Option<String>,
    /// Recommended exposure tier shown to operators during onboarding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recommended_exposure: Option<Exposure>,
    /// Secrets the preset asks the operator to supply or generate.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<PresetSecretSpec>,
}

impl Preset {
    /// Resolves the container service name, defaulting to the preset name.
    #[must_use]
    pub fn service_name(&self) -> &str {
        self.service.as_deref().unwrap_or(&self.name)
    }

    /// Converts the preset into an inspection result for the wizard flow.
    #[must_use]
    pub fn to_inspected_source(&self) -> InspectedSource {
        let mut source = InspectedSource::new(SourceStrategy::PresetImage);
        let primary = self.service_name();
        let primary_image = display_reference(&self.image, self.image_track.as_ref());
        let mut info = ServiceInfo::new(primary, Some(primary_image));
        info.ports = self.ports.clone();
        for volume in &self.volumes {
            let service = volume.service.as_deref().unwrap_or(primary);
            if service == primary {
                info.volume_targets.push(volume.container_path.clone());
                continue;
            }
            let volume_image = volume
                .image
                .as_ref()
                .map(|image| display_reference(image, volume.image_track.as_ref()));
            if let Some(existing) = source.services.iter_mut().find(|item| item.name == service) {
                existing.volume_targets.push(volume.container_path.clone());
                if existing.image.is_none() {
                    existing.image = volume_image;
                }
            } else {
                let mut item = ServiceInfo::new(service, volume_image);
                item.volume_targets.push(volume.container_path.clone());
                source.services.push(item);
            }
        }
        source.services.insert(0, info);
        source
    }

    /// Rejects presets that cannot describe a deployable service.
    pub fn validate(&self) -> InspectResult<()> {
        if self.name.trim().is_empty() {
            return Err(InspectError::InvalidPreset("name cannot be empty".into()));
        }
        if self.image.trim().is_empty() {
            return Err(InspectError::InvalidPreset(format!(
                "preset '{}' has an empty image reference",
                self.name
            )));
        }
        catalog::validate_preset_secrets(&self.name, &self.secrets, &self.env_templates)?;
        Ok(())
    }
}

mod builtin;
mod catalog;
mod password;

pub use builtin::builtin_presets;
pub use catalog::{
    PresetCatalogEntry, PresetPath, PresetSecretSpec, builtin_preset_catalog, find_preset_entry,
    format_preset_list, preset_catalog,
};
pub use password::{
    GENERATED_PASSWORD_LENGTH, MIN_RECOMMENDED_SECRET_LENGTH, SAFE_PASSWORD_ALPHABET,
    generate_preset_password, generate_safe_password, secret_strength_warning,
};

/// Loads custom preset TOML files from `dir`, sorted by filename.
pub fn load_custom_presets(dir: &Path) -> InspectResult<Vec<Preset>> {
    let mut files: Vec<PathBuf> = Vec::new();
    if dir.is_dir() {
        for entry in std::fs::read_dir(dir).map_err(|source| InspectError::Io {
            path: dir.to_path_buf(),
            source,
        })? {
            let entry = entry.map_err(|source| InspectError::Io {
                path: dir.to_path_buf(),
                source,
            })?;
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) == Some("toml") {
                files.push(path);
            }
        }
    }
    files.sort();

    let mut presets = Vec::with_capacity(files.len());
    for path in files {
        let contents = std::fs::read_to_string(&path).map_err(|source| InspectError::Io {
            path: path.clone(),
            source,
        })?;
        let preset: Preset = toml::from_str(&contents)?;
        preset.validate()?;
        presets.push(preset);
    }
    Ok(presets)
}

/// Merges built-in presets with custom presets, allowing custom overrides by name.
pub fn load_all_presets(presets_dir: &Path) -> InspectResult<Vec<Preset>> {
    let mut presets = builtin_presets();
    for custom in load_custom_presets(presets_dir)? {
        presets.retain(|preset| preset.name != custom.name);
        presets.push(custom);
    }
    Ok(presets)
}

/// Builds a non-versioned display reference from repository and track hint.
fn display_reference(repository: &str, track: Option<&ImageTrack>) -> String {
    match track.map(ImageTrack::track_hint) {
        Some(hint) if !hint.is_empty() => format!("{repository}:{hint}"),
        _ => repository.to_owned(),
    }
}

/// Looks up a preset by name across the built-in and custom catalog.
pub fn find_preset(presets_dir: &Path, name: &str) -> InspectResult<Option<Preset>> {
    Ok(load_all_presets(presets_dir)?
        .into_iter()
        .find(|preset| preset.name == name))
}
