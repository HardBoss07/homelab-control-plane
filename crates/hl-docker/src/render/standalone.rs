use hl_core::{BuildMode, PathLayout, SourceType, StackConfig};
use serde_json::{Map, Value, json};

use super::init_perms::add_init_services;
use super::preset_env::{apply_preset_env, manifest_domain};
use super::yaml::{
    PROXY_NETWORK, host_path, proxy_network_mapping, referenced_services, routed_services,
    service_env_file, service_volumes,
};

/// Renders a complete `compose.yml` for Dockerfile-only repositories and vendored presets.
#[must_use]
pub fn render_standalone(layout: &PathLayout, stack_name: &str, stack: &StackConfig) -> Value {
    let routed = routed_services(stack);
    let mut names = referenced_services(stack);
    if names.is_empty() {
        names.insert(stack_name.to_owned());
    }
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
    let mut services = Map::new();
    for (index, service) in names.iter().enumerate() {
        let mut body = service_body(layout, stack_name, stack, service);
        apply_preset_env(layout, stack, service, domain.as_deref(), &mut body);
        if index == 0 || routed_names.contains(service) {
            body.insert("networks".to_owned(), json!([PROXY_NETWORK]));
        }
        services.insert(service.clone(), Value::Object(body));
    }
    add_init_services(layout, stack_name, stack, &mut services);

    json!({
        "services": Value::Object(services),
        "networks": proxy_network_mapping(),
    })
}

fn service_body(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
    service: &str,
) -> Map<String, Value> {
    let mut body = Map::new();

    match image_reference(stack) {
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
