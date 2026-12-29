use std::collections::BTreeMap;

use hl_core::{PathLayout, SourceType, StackConfig};
use hl_inspect::pinning::fallback_service_image;
use hl_inspect::{Preset, parse_compose_file};

use super::super::yaml::source_compose_file;

pub(super) fn stack_preset(layout: &PathLayout, stack: &StackConfig) -> Option<Preset> {
    let name = stack.preset.as_deref()?;
    hl_inspect::find_preset(&layout.presets_dir(), name)
        .ok()
        .flatten()
}

pub(super) fn compose_service_images(
    layout: &PathLayout,
    stack_name: &str,
) -> (BTreeMap<String, String>, usize) {
    let Some(compose) = source_compose_file(layout, stack_name) else {
        return (BTreeMap::new(), 0);
    };
    let Ok(inspected) = parse_compose_file(&compose) else {
        return (BTreeMap::new(), 0);
    };
    let total = inspected.services.len();
    let images = inspected
        .services
        .into_iter()
        .filter_map(|service| service.image.map(|image| (service.name, image)))
        .collect();
    (images, total)
}

pub(super) fn explicit_image(
    stack: &StackConfig,
    preset: Option<&Preset>,
    service: &str,
    allow_stack_image: bool,
) -> Option<String> {
    let image = stack.image.clone()?;
    if stack.source_type == SourceType::Preset {
        let preset = preset?;
        if preset.service_name() != service {
            return None;
        }
        let default = fallback_service_image(preset, service)?;
        return (image != default).then_some(image);
    }
    allow_stack_image.then_some(image)
}

pub(super) fn service_image(
    stack: &StackConfig,
    preset: Option<&Preset>,
    service: &str,
    allow_stack_image: bool,
) -> Option<String> {
    if stack.source_type == SourceType::Preset
        && let Some(preset) = preset
    {
        if preset.service_name() == service
            && let Some(image) = stack.image.clone()
        {
            return Some(image);
        }
        return fallback_service_image(preset, service);
    }
    if allow_stack_image && stack.image.is_some() {
        return stack.image.clone();
    }
    preset.and_then(|preset| fallback_service_image(preset, service))
}
