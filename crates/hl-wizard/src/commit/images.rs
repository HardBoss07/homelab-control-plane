//! Resolves tracked preset images during stack materialization.

use std::collections::BTreeMap;

use hl_core::{PathLayout, SourceType, StackConfig};
use hl_inspect::pinning::{
    CurlTransport, INIT_PERMS_IMAGE_KEY, resolve_init_perms_image, resolve_preset,
};

use crate::data::AddStackData;
use crate::error::WizardResult;

/// Resolves every tracked preset image and the generated init container image,
/// returning the per-service reference cache and explicit resolution warnings.
pub(super) fn resolve_stack_images(
    layout: &PathLayout,
    data: &AddStackData,
    stack: &mut StackConfig,
) -> WizardResult<(BTreeMap<String, String>, Vec<String>)> {
    let transport = CurlTransport;
    let mut images = BTreeMap::new();
    let mut warnings = Vec::new();
    if stack.source_type == SourceType::Preset
        && let Some(name) = stack.preset.as_deref()
        && let Ok(Some(preset)) = hl_inspect::find_preset(&layout.presets_dir(), name)
    {
        let resolution = resolve_preset(&preset, &transport);
        warnings.extend(resolution.warnings);
        images.extend(resolution.images);
        if let Some(primary) = images.get(preset.service_name()) {
            stack.image = Some(primary.clone());
        }
    }
    if needs_init_perms(data) {
        let alpine = resolve_init_perms_image(&transport, &mut warnings);
        images.insert(INIT_PERMS_IMAGE_KEY.to_owned(), alpine);
    }
    Ok((images, warnings))
}

fn needs_init_perms(data: &AddStackData) -> bool {
    data.volumes
        .iter()
        .any(|volume| volume.uid.is_some() || volume.gid.is_some())
}
