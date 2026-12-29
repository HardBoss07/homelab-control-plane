use std::collections::BTreeMap;

use crate::error::DockerResult;
use hl_core::{BuildMode, PathLayout, SourceType, StackConfig};
use hl_inspect::pinning::{
    INIT_PERMS_IMAGE_KEY, ImagePolicy, ImageTrack, fallback_reference, fallback_service_image,
    load_resolved_images,
};
use hl_inspect::{DatabaseEngine, Preset};
use serde_json::{Map, Value, json};

use super::database::engine_healthcheck;
use super::init_perms::add_init_services;
use super::preset_env::{apply_preset_env, manifest_domain, manifest_proxy_network};
use super::yaml::{
    host_path, merge_depends_on, referenced_services, routed_services, service_env_file,
    service_volumes, stack_network_name,
};

/// Renders a complete `compose.yml` for Dockerfile-only repositories and vendored presets.
///
/// Every service joins the per-stack internal network. Routed services also
/// join the shared proxy network, and app services are gated on healthy
/// same-stack database companions through `depends_on`.
pub fn render_standalone(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
) -> DockerResult<Value> {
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
    let internal_network = stack_network_name(stack_name);
    let resolved = load_resolved_images(layout, stack_name)?;
    let mut services = Map::new();
    let mut databases: Vec<String> = Vec::new();
    let mut gated_databases: Vec<String> = Vec::new();
    for service in &names {
        let image = service_image(stack, preset.as_ref(), service, &resolved);
        let engine = image.as_deref().and_then(DatabaseEngine::from_image);
        let mut body = service_body(layout, stack_name, stack, service, image);
        apply_preset_env(layout, stack, service, domain.as_deref(), &mut body);
        let healthcheck = preset
            .as_ref()
            .and_then(|preset| preset.healthcheck(service))
            .or_else(|| engine.and_then(engine_healthcheck));
        if let Some((test, start_period)) = healthcheck {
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
        let networks: Vec<Value> = if routed_names.contains(service) {
            vec![json!(proxy_network_name), json!(internal_network)]
        } else {
            vec![json!(internal_network)]
        };
        body.insert("networks".to_owned(), Value::Array(networks));
        if engine.is_some() {
            databases.push(service.clone());
            if healthcheck.is_some() {
                gated_databases.push(service.clone());
            }
        }
        services.insert(service.clone(), Value::Object(body));
    }

    for service in &names {
        if databases.contains(service) {
            continue;
        }
        if let Some(Value::Object(body)) = services.get_mut(service.as_str()) {
            for database in &gated_databases {
                merge_depends_on(body, database.as_str(), "service_healthy");
            }
        }
    }

    let alpine_image = resolved
        .get(INIT_PERMS_IMAGE_KEY)
        .cloned()
        .unwrap_or_else(|| fallback_reference(&ImagePolicy::new("alpine", ImageTrack::major(3))));
    add_init_services(layout, stack_name, stack, &alpine_image, &mut services);
    for (name, service) in services.iter_mut() {
        if name.starts_with("init-perms-")
            && let Value::Object(body) = service
        {
            body.insert(
                "networks".to_owned(),
                Value::Array(vec![json!(internal_network.clone())]),
            );
        }
    }

    Ok(json!({
        "services": Value::Object(services),
        "networks": json!({
            (proxy_network_name): { "external": true },
            (internal_network.as_str()): { "internal": true },
        }),
    }))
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

fn service_image(
    stack: &StackConfig,
    preset: Option<&Preset>,
    service: &str,
    resolved: &BTreeMap<String, String>,
) -> Option<String> {
    if stack.source_type != SourceType::Preset {
        if let Some(image) = image_reference(stack) {
            return Some(image);
        }
        return resolved.get(service).cloned();
    }
    if let Some(preset) = preset {
        let default = fallback_service_image(preset, service);
        if preset.service_name() == service
            && let Some(image) = stack.image.clone()
            && Some(&image) != default.as_ref()
        {
            return Some(image);
        }
        return resolved.get(service).cloned().or(default);
    }
    stack
        .image
        .clone()
        .or_else(|| resolved.get(service).cloned())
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

    body.insert(
        "env_file".to_owned(),
        service_env_file(layout, stack_name, service),
    );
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
