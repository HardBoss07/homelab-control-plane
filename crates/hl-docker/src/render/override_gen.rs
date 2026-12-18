use hl_core::{PathLayout, StackConfig};
use serde_json::{Map, Value, json};

use super::init_perms::add_init_services;
use super::preset_env::{apply_preset_env, manifest_domain, manifest_proxy_network};
use super::yaml::{referenced_services, routed_services, service_env_file, service_volumes};

/// Renders a thin `compose.override.yml` for an upstream Compose repository.
///
/// The override never mutates the upstream file. It attaches routed services to
/// the shared proxy network, injects the scoped `.env`, and binds host data paths.
#[must_use]
pub fn render_override(layout: &PathLayout, stack_name: &str, stack: &StackConfig) -> Value {
    let routed = routed_services(stack);
    let domain = manifest_domain(layout);
    let proxy_network = manifest_proxy_network(layout);
    let proxy_network_name = proxy_network.as_str();
    let mut services = Map::new();

    for service in referenced_services(stack) {
        let mut body = Map::new();
        body.insert("env_file".to_owned(), service_env_file(layout, stack_name));

        let volumes = service_volumes(layout, stack_name, stack, &service);
        if !volumes.is_empty() {
            body.insert("volumes".to_owned(), Value::Array(volumes));
        }

        if let Some(user) = service_user(stack, &service) {
            body.insert("user".to_owned(), Value::String(user));
        }

        apply_preset_env(layout, stack, &service, domain.as_deref(), &mut body);

        if routed.contains(&service) {
            body.insert(
                "networks".to_owned(),
                json!({ "default": {}, (proxy_network_name): {} }),
            );
        }

        services.insert(service, Value::Object(body));
    }

    add_init_services(layout, stack_name, stack, &mut services);

    if services.is_empty() {
        services.insert(
            stack_name.to_owned(),
            json!({
                "env_file": service_env_file(layout, stack_name),
                "networks": { (proxy_network_name): {} },
            }),
        );
    }

    json!({
        "services": Value::Object(services),
        "networks": {
            "default": {},
            (proxy_network_name): { "external": true },
        },
    })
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
