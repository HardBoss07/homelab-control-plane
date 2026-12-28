//! Resolves tracked preset images during stack materialization.

use std::collections::BTreeMap;

use hl_core::{PathLayout, SourceType, StackConfig};
use hl_inspect::pinning::{
    CurlTransport, INIT_PERMS_IMAGE_KEY, fallback_service_image, resolve_init_perms_image,
    resolve_preset,
};

use crate::error::WizardResult;

/// Resolves every tracked preset image and the generated init container image,
/// returning the per-service reference cache and explicit resolution warnings.
pub(super) fn resolve_stack_images(
    layout: &PathLayout,
    stack: &mut StackConfig,
) -> WizardResult<(BTreeMap<String, String>, Vec<String>)> {
    let transport = CurlTransport;
    let mut images = BTreeMap::new();
    let mut warnings = Vec::new();
    let preset = if stack.source_type == SourceType::Preset {
        match stack.preset.as_deref() {
            Some(name) => hl_inspect::find_preset(&layout.presets_dir(), name)?,
            None => None,
        }
    } else {
        None
    };
    if let Some(preset) = preset {
        let resolution = resolve_preset(&preset, &transport);
        warnings.extend(resolution.warnings);
        images.extend(resolution.images);
        let primary = preset.service_name();
        let recommended = images.get(primary).cloned();
        let explicit = stack.image.clone().filter(|image| !image.trim().is_empty());
        let preset_default = fallback_service_image(&preset, primary);
        match explicit {
            Some(image) if Some(&image) != preset_default.as_ref() => {
                if let Some(recommended) = recommended
                    && recommended != image
                {
                    warnings.push(format!(
                        "explicit image '{image}' for service '{primary}' overrides \
                         resolved image '{recommended}'"
                    ));
                }
            }
            _ => {
                if let Some(recommended) = recommended {
                    stack.image = Some(recommended);
                }
            }
        }
    }
    if needs_init_perms(stack) {
        let alpine = resolve_init_perms_image(&transport, &mut warnings);
        images.insert(INIT_PERMS_IMAGE_KEY.to_owned(), alpine);
    }
    Ok((images, warnings))
}

fn needs_init_perms(stack: &StackConfig) -> bool {
    stack
        .volumes
        .iter()
        .any(|volume| volume.uid.is_some() || volume.gid.is_some())
}
