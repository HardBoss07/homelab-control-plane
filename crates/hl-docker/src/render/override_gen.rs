use std::collections::BTreeMap;

use hl_core::{PathLayout, SourceType, StackConfig};
use hl_inspect::pinning::{
    INIT_PERMS_IMAGE_KEY, ImagePolicy, ImageTrack, fallback_reference, fallback_service_image,
    load_resolved_images,
};
use hl_inspect::{DatabaseEngine, Preset, parse_compose_file};
use serde_json::{Map, Value, json};

use super::database::engine_healthcheck;
use super::init_perms::add_init_services;
use super::preset_env::{apply_preset_env, manifest_domain, manifest_proxy_network};
use super::yaml::{
    merge_depends_on, referenced_services, routed_services, service_env_file, service_volumes,
    source_compose_file, stack_network_name,
};

/// Renders a thin `compose.override.yml` for an upstream Compose repository.
///
/// The override never mutates the upstream file. It attaches every rendered
/// service to the per-stack internal network, attaches routed services to the
/// shared proxy network, injects the scoped `.env`, and binds host data paths.
#[must_use]
pub fn render_override(layout: &PathLayout, stack_name: &str, stack: &StackConfig) -> Value {
    let routed = routed_services(stack);
    let domain = manifest_domain(layout);
    let proxy_network = manifest_proxy_network(layout);
    let proxy_network_name = proxy_network.as_str();
    let internal_network = stack_network_name(stack_name);
    let preset = stack_preset(layout, stack);
    let (compose_images, compose_count) = compose_service_images(layout, stack_name);
    let multi_service = compose_count > 1;
    let mut names = referenced_services(stack);
    for name in compose_images.keys() {
        names.insert(name.clone());
    }
    let mut services = Map::new();
    let mut databases = Vec::new();
    let mut gated_databases = Vec::new();
    for service in &names {
        let mut body = Map::new();
        body.insert(
            "env_file".to_owned(),
            service_env_file(layout, stack_name, service),
        );

        let volumes = service_volumes(layout, stack_name, stack, service);
        if !volumes.is_empty() {
            body.insert("volumes".to_owned(), Value::Array(volumes));
        }

        if let Some(user) = service_user(stack, service) {
            body.insert("user".to_owned(), Value::String(user));
        }

        apply_preset_env(layout, stack, service, domain.as_deref(), &mut body);

        let single_route = stack.routes.len() == 1
            && stack
                .routes
                .first()
                .is_some_and(|route| route.service.as_str() == service.as_str());
        let allow_stack_image = !multi_service
            || service == stack_name
            || (!names.contains(stack_name) && single_route);
        let explicit = explicit_image(stack, preset.as_ref(), service, allow_stack_image);
        let image = explicit
            .clone()
            .or_else(|| compose_images.get(service).cloned())
            .or_else(|| service_image(stack, preset.as_ref(), service, allow_stack_image));
        if let Some(image) = &image
            && (explicit.is_some() || !compose_images.contains_key(service))
        {
            body.insert("image".to_owned(), Value::String(image.clone()));
        }
        let engine = image.as_deref().and_then(DatabaseEngine::from_image);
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
        if engine.is_some() {
            databases.push(service.clone());
            if healthcheck.is_some() {
                gated_databases.push(service.clone());
            }
        }

        let networks = if routed.contains(service) {
            json!({
                "default": {},
                (internal_network.as_str()): {},
                (proxy_network_name): {},
            })
        } else {
            json!({
                "default": {},
                (internal_network.as_str()): {},
            })
        };
        body.insert("networks".to_owned(), networks);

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

    let resolved = load_resolved_images(layout, stack_name);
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
                json!({
                    "default": {},
                    (internal_network.as_str()): {},
                }),
            );
        }
    }

    if services.is_empty() {
        services.insert(
            stack_name.to_owned(),
            json!({
                "env_file": service_env_file(layout, stack_name, stack_name),
                "networks": {
                    "default": {},
                    (internal_network.as_str()): {},
                    (proxy_network_name): {},
                },
            }),
        );
    }

    json!({
        "services": Value::Object(services),
        "networks": {
            "default": {},
            (proxy_network_name): { "external": true },
            (internal_network.as_str()): { "internal": true },
        },
    })
}

fn stack_preset(layout: &PathLayout, stack: &StackConfig) -> Option<Preset> {
    let name = stack.preset.as_deref()?;
    hl_inspect::find_preset(&layout.presets_dir(), name)
        .ok()
        .flatten()
}

fn compose_service_images(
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

fn explicit_image(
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

fn service_image(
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

fn service_user(stack: &StackConfig, service: &str) -> Option<String> {
    stack
        .volumes
        .iter()
        .filter(|volume| volume.container_service == service)
        .find_map(|volume| match (volume.uid, volume.gid) {
            (Some(uid), Some(gid)) => Some(format!("{uid}:{gid}")),
            (Some(uid), None) => Some(uid.to_string()),
            (None, _) => None,
        })
}
