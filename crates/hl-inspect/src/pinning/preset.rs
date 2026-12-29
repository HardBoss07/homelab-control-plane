//! Preset materialization helpers that resolve tracked images and cache results.

use std::collections::BTreeMap;
use std::path::PathBuf;

use hl_core::{PathLayout, atomic_write_str};

use crate::error::{InspectError, InspectResult};
use crate::pinning::policy::{ImagePolicy, ImageTrack, fallback_reference};
use crate::pinning::resolver::{ImageResolver, ResolveError};
use crate::pinning::transport::RegistryTransport;
use crate::presets::Preset;

/// Key used in the resolved image cache for the generated init container.
pub const INIT_PERMS_IMAGE_KEY: &str = "init-perms";

/// Result of resolving every tracked image in a preset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetResolution {
    /// Service name (or `init-perms`) to full resolved image reference.
    pub images: BTreeMap<String, String>,
    /// Explicit offline or rate-limit warnings for images left on hints.
    pub warnings: Vec<String>,
}

/// Returns the per-stack resolved image cache path under runtime.
#[must_use]
pub fn resolved_images_path(layout: &PathLayout, stack: &str) -> PathBuf {
    layout
        .runtime_dir()
        .join("images")
        .join(format!("{stack}.toml"))
}

/// Loads cached resolved images for one stack; a missing cache returns an
/// empty map while unreadable or corrupt caches surface typed errors.
pub fn load_resolved_images(
    layout: &PathLayout,
    stack: &str,
) -> InspectResult<BTreeMap<String, String>> {
    let path = resolved_images_path(layout, stack);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(source) => return Err(InspectError::Io { path, source }),
    };
    let map = toml::from_str::<BTreeMap<String, String>>(&text)?;
    Ok(map)
}

/// Writes the resolved image cache for one stack atomically.
pub fn write_resolved_images(
    layout: &PathLayout,
    stack: &str,
    images: &BTreeMap<String, String>,
) -> InspectResult<()> {
    let path = resolved_images_path(layout, stack);
    if images.is_empty() {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(InspectError::Io { path, source }),
        };
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| InspectError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let text = toml::to_string_pretty(images)
        .map_err(|error| InspectError::ImageResolution(error.to_string()))?;
    atomic_write_str(&path, &text).map_err(InspectError::from)?;
    Ok(())
}

/// Returns the tracked image policies declared by a preset, keyed by service.
#[must_use]
pub fn preset_policies(preset: &Preset) -> Vec<(String, ImagePolicy)> {
    let mut policies = Vec::new();
    let primary = preset.service_name().to_owned();
    if let Some(track) = &preset.image_track {
        policies.push((
            primary.clone(),
            ImagePolicy::new(preset.image.clone(), track.clone()),
        ));
    }
    for volume in &preset.volumes {
        let Some(image) = volume.image.as_deref() else {
            continue;
        };
        let Some(track) = &volume.image_track else {
            continue;
        };
        let service = volume.service.clone().unwrap_or_else(|| primary.clone());
        if !policies.iter().any(|(existing, _)| existing == &service) {
            policies.push((service, ImagePolicy::new(image, track.clone())));
        }
    }
    policies
}

/// Resolves every tracked preset image, converting offline or rate-limit
/// failures into explicit warnings and policy-only fallback references.
pub fn resolve_preset<T: RegistryTransport>(preset: &Preset, transport: &T) -> PresetResolution {
    let resolver = ImageResolver::new(transport);
    let mut images = BTreeMap::new();
    let mut warnings = Vec::new();
    for (service, policy) in preset_policies(preset) {
        match resolver.resolve(&policy) {
            Ok(resolved) => {
                images.insert(service, resolved.reference);
            }
            Err(error) => {
                warnings.push(format_warning(&service, &error));
                images.insert(service, fallback_reference(&policy));
            }
        }
    }
    PresetResolution { images, warnings }
}

/// Resolves the generated init container image on the Alpine 3.x track.
pub fn resolve_init_perms_image<T: RegistryTransport>(
    transport: &T,
    warnings: &mut Vec<String>,
) -> String {
    let policy = ImagePolicy::new("alpine", ImageTrack::major(3));
    let resolver = ImageResolver::new(transport);
    match resolver.resolve(&policy) {
        Ok(resolved) => resolved.reference,
        Err(error) => {
            warnings.push(format_warning(INIT_PERMS_IMAGE_KEY, &error));
            fallback_reference(&policy)
        }
    }
}

/// Returns the offline fallback reference for one preset service.
#[must_use]
pub fn fallback_service_image(preset: &Preset, service: &str) -> Option<String> {
    if let Some((_, policy)) = preset_policies(preset)
        .into_iter()
        .find(|(name, _)| name == service)
    {
        return Some(fallback_reference(&policy));
    }
    if service == preset.service_name() {
        return Some(preset.image.clone());
    }
    preset
        .volumes
        .iter()
        .find(|volume| {
            volume
                .service
                .as_deref()
                .is_some_and(|candidate| candidate == service)
        })
        .and_then(|volume| volume.image.clone())
}

fn format_warning(service: &str, error: &ResolveError) -> String {
    format!("image pinning warning for {service}: {error}")
}
