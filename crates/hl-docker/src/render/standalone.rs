use hl_core::{BuildMode, PathLayout, SourceType, StackConfig};
use hl_inspect::Preset;
use serde_json::{Map, Value, json};

use super::init_perms::add_init_services;
use super::preset_env::{apply_preset_env, manifest_domain, manifest_proxy_network};
use super::yaml::{
    host_path, proxy_network_mapping, referenced_services, routed_services, service_env_file,
    service_volumes,
};

/// Renders a complete `compose.yml` for Dockerfile-only repositories and vendored presets.
#[must_use]
pub fn render_standalone(layout: &PathLayout, stack_name: &str, stack: &StackConfig) -> Value {
    let routed = routed_services(stack);
    let mut names = referenced_services(stack);
    if names.is_empty() {
        names.insert(stack_name.to_owned());
    }
    let preset = stack_preset(layout, stack);
    let routed_names: Vec<String> = if names.len() == 1 {
        names.iter().cloned().collect()
    } else {
        names
            .iter()
            .filter(|name| routed.contains(*name))
            .cloned()
            .collect()
    };

    let domain = manifest_domain(layout);
    let proxy_network = manifest_proxy_network(layout);
    let proxy_network_name = proxy_network.as_str();
    let mut services = Map::new();
    for (index, service) in names.iter().enumerate() {
        let image = service_image(stack, preset.as_ref(), service);
        let mut body = service_body(layout, stack_name, stack, service, image);
        apply_preset_env(layout, stack, service, domain.as_deref(), &mut body);
        if let Some(preset) = preset.as_ref()
            && let Some((test, start_period)) = preset.healthcheck(service)
        {
            body.insert(
                "healthcheck".to_owned(),
                json!({
                    "test": ["CMD-SHELL", test],
                    "interval": "30s",
                    "timeout": "10s",
                    "retries": 5,
                    "start_period": start_period,
                }),
            );
        }
        let companion = is_companion(preset.as_ref(), service);
        if !companion && (index == 0 || routed_names.contains(service)) {
            body.insert("networks".to_owned(), json!([proxy_network_name]));
        }
        services.insert(service.clone(), Value::Object(body));
    }
    add_init_services(layout, stack_name, stack, &mut services);

    json!({
        "services": Value::Object(services),
        "networks": proxy_network_mapping(proxy_network_name),
    })
}

fn stack_preset(layout: &PathLayout, stack: &StackConfig) -> Option<Preset> {
    if stack.source_type != SourceType::Preset {
        return None;
    }
    let name = stack.preset.as_deref()?;
    hl_inspect::find_preset(&layout.presets_dir(), name)
        .ok()
        .flatten()
}

fn is_companion(preset: Option<&Preset>, service: &str) -> bool {
    preset.is_some_and(|preset| {
        preset.service_name() != service
            && preset
                .volumes
                .iter()
                .any(|volume| volume.service.as_deref() == Some(service))
    })
}

fn service_image(stack: &StackConfig, preset: Option<&Preset>, service: &str) -> Option<String> {
    if stack.source_type != SourceType::Preset {
        return image_reference(stack);
    }
    let companion = preset
        .filter(|preset| preset.service_name() != service)
        .and_then(|preset| {
            preset
                .volumes
                .iter()
                .find(|volume| volume.service.as_deref() == Some(service))
        })
        .and_then(|volume| volume.image.clone());
    companion
        .or_else(|| stack.image.clone())
        .or_else(|| preset.map(|preset| preset.image.clone()))
}

fn service_body(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
    service: &str,
    image: Option<String>,
) -> Map<String, Value> {
    let mut body = Map::new();

    match image {
        Some(image) => {
            body.insert("image".to_owned(), json!(image));
        }
        None => {
            body.insert(
                "build".to_owned(),
                json!({ "context": host_path(&layout.stack_source_dir(stack_name)) }),
            );
        }
    }

    body.insert("env_file".to_owned(), service_env_file(layout, stack_name));
    body.insert("restart".to_owned(), json!("unless-stopped"));

    let volumes = service_volumes(layout, stack_name, stack, service);
    if !volumes.is_empty() {
        body.insert("volumes".to_owned(), Value::Array(volumes));
    }

    body
}

/// Returns the image reference for preset and image sources, if any.
#[must_use]
pub fn image_reference(stack: &StackConfig) -> Option<String> {
    match stack.source_type {
        SourceType::Image => stack.image.clone(),
        SourceType::Preset => stack.image.clone(),
        SourceType::Git if stack.build_mode == BuildMode::Image => stack.image.clone(),
        SourceType::Git => None,
    }
}
