use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use hl_core::{PathLayout, StackConfig};
use hl_inspect::find_compose_file;
use serde_json::{Map, Value, json};

/// Shared external network that Traefik and routed services attach to.
pub const PROXY_NETWORK: &str = hl_core::PROXY_NETWORK;

/// Returns the generated runtime `.env` path for one stack service.
#[must_use]
pub fn env_file_path(layout: &PathLayout, stack: &str, service: &str) -> PathBuf {
    layout.service_env_file(stack, service)
}

/// Returns the generated override path for a stack.
#[must_use]
pub fn override_file_path(layout: &PathLayout, stack: &str) -> PathBuf {
    layout
        .runtime_stack_dir(stack)
        .join(hl_core::COMPOSE_OVERRIDE_FILE_NAME)
}

/// Returns the generated standalone compose path for a stack.
#[must_use]
pub fn standalone_file_path(layout: &PathLayout, stack: &str) -> PathBuf {
    layout
        .runtime_stack_dir(stack)
        .join(hl_core::COMPOSE_STANDALONE_FILE_NAME)
}

/// Renders a host path using forward slashes so Compose accepts it on every platform.
#[must_use]
pub fn host_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Returns the sorted set of services referenced by routes and volume mappings.
#[must_use]
pub fn referenced_services(stack: &StackConfig) -> BTreeSet<String> {
    let mut services = BTreeSet::new();
    for route in &stack.routes {
        services.insert(route.service.clone());
    }
    for volume in &stack.volumes {
        services.insert(volume.container_service.clone());
    }
    services
}

/// Returns the routed services that must join the shared proxy network.
#[must_use]
pub fn routed_services(stack: &StackConfig) -> BTreeSet<String> {
    stack
        .routes
        .iter()
        .map(|route| route.service.clone())
        .collect()
}

/// Builds the bind-volume list for one service.
#[must_use]
pub fn service_volumes(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
    service: &str,
) -> Vec<Value> {
    stack
        .volumes
        .iter()
        .filter(|volume| volume.container_service == service)
        .map(|volume| {
            let host = layout
                .stack_data_dir(stack_name)
                .join(volume.host_subpath.trim());
            json!(format!("{}:{}", host_path(&host), volume.container_path))
        })
        .collect()
}

/// Returns the per-stack internal network name that every stack service joins.
#[must_use]
pub fn stack_network_name(stack_name: &str) -> String {
    format!("{stack_name}-internal")
}

/// Merges one `depends_on` entry into a service body, tolerating the Object
/// and sequence forms that upstream Compose files may already use.
pub fn merge_depends_on(target: &mut Map<String, Value>, name: &str, condition: &str) {
    let depends = target
        .entry("depends_on".to_owned())
        .or_insert_with(|| json!({}));
    let mut merged = match std::mem::take(depends) {
        Value::Object(map) => map,
        Value::Array(items) => items
            .iter()
            .filter_map(Value::as_str)
            .map(|dep| (dep.to_owned(), json!({ "condition": "service_started" })))
            .collect(),
        _ => Map::new(),
    };
    merged.insert(name.to_owned(), json!({ "condition": condition }));
    *depends = Value::Object(merged);
}

/// Builds the per-service `env_file` value.
#[must_use]
pub fn service_env_file(layout: &PathLayout, stack_name: &str, service: &str) -> Value {
    json!([host_path(&env_file_path(layout, stack_name, service))])
}

/// Returns the upstream Compose file provided by a source tree, if any.
/// Precedence follows `hl_inspect::find_compose_file`: `docker-compose.yml`
/// beats `compose.yml` so onboarding and deployment select the same file.
#[must_use]
pub fn source_compose_file(layout: &PathLayout, stack_name: &str) -> Option<PathBuf> {
    find_compose_file(&layout.stack_source_dir(stack_name))
}
