use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{InspectError, InspectResult};
use crate::model::{InspectedSource, ServiceInfo, SourceStrategy};

/// Host subpath to container path binding defined by a preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresetVolume {
    pub host_subpath: String,
    pub container_path: String,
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
}

/// Reusable blueprint for a vendored service or container image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub image: String,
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
        let mut info = ServiceInfo::new(self.service_name(), Some(self.image.clone()));
        info.ports = self.ports.clone();
        info.volume_targets = self
            .volumes
            .iter()
            .map(|volume| volume.container_path.clone())
            .collect();
        source.services.push(info);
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
        Ok(())
    }
}

/// Returns the built-in preset catalog.
#[must_use]
pub fn builtin_presets() -> Vec<Preset> {
    vec![
        Preset {
            name: "nextcloud".into(),
            description: Some("Self-hosted file sync and collaboration platform".into()),
            image: "nextcloud:latest".into(),
            service: None,
            ports: vec![80],
            volumes: vec![volume("data", "/var/www/html", 33, 33)],
            env_templates: nextcloud_env_templates(),
            backup_hook: None,
        },
        Preset {
            name: "jellyfin".into(),
            description: Some("Media server for movies, shows, and music".into()),
            image: "jellyfin/jellyfin:latest".into(),
            service: None,
            ports: vec![8096],
            volumes: vec![
                volume("config", "/config", 1000, 1000),
                volume("cache", "/cache", 1000, 1000),
            ],
            env_templates: Vec::new(),
            backup_hook: None,
        },
        Preset {
            name: "vaultwarden".into(),
            description: Some("Lightweight Bitwarden-compatible password vault".into()),
            image: "vaultwarden/server:latest".into(),
            service: None,
            ports: vec![80],
            volumes: vec![volume("data", "/data", 0, 0)],
            env_templates: Vec::new(),
            backup_hook: None,
        },
        Preset {
            name: "portainer".into(),
            description: Some("Container management interface".into()),
            image: "portainer/portainer-ce:latest".into(),
            service: None,
            ports: vec![9443],
            volumes: vec![volume("data", "/data", 0, 0)],
            env_templates: Vec::new(),
            backup_hook: None,
        },
        Preset {
            name: "immich".into(),
            description: Some("Photo and video backup platform".into()),
            image: "ghcr.io/immich-app/immich-server:release".into(),
            service: None,
            ports: vec![2283],
            volumes: vec![volume("data", "/data", 1000, 1000)],
            env_templates: Vec::new(),
            backup_hook: Some("pg_dump -U immich immich".into()),
        },
        Preset {
            name: "forgejo".into(),
            description: Some("Lightweight self-hosted Git service".into()),
            image: "codeberg.org/forgejo/forgejo:latest".into(),
            service: None,
            ports: vec![3000],
            volumes: vec![volume("data", "/data", 1000, 1000)],
            env_templates: Vec::new(),
            backup_hook: None,
        },
    ]
}

fn nextcloud_env_templates() -> Vec<PresetEnvTemplate> {
    vec![
        env_template("NEXTCLOUD_TRUSTED_DOMAINS", "{hosts}"),
        env_template("OVERWRITEPROTOCOL", "https"),
        env_template("OVERWRITECLIURL", "https://{host}"),
        env_template("TRUSTED_PROXIES", "{proxy_cidr}"),
    ]
}

fn env_template(key: &str, template: &str) -> PresetEnvTemplate {
    PresetEnvTemplate {
        key: key.into(),
        template: template.into(),
    }
}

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

/// Looks up a preset by name across the built-in and custom catalog.
pub fn find_preset(presets_dir: &Path, name: &str) -> InspectResult<Option<Preset>> {
    Ok(load_all_presets(presets_dir)?
        .into_iter()
        .find(|preset| preset.name == name))
}

fn volume(host_subpath: &str, container_path: &str, uid: u32, gid: u32) -> PresetVolume {
    PresetVolume {
        host_subpath: host_subpath.into(),
        container_path: container_path.into(),
        uid: Some(uid),
        gid: Some(gid),
    }
}
