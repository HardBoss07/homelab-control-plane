use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use hl_core::{PathLayout, StackConfig};
use hl_inspect::find_compose_file;
use serde_json::{Value, json};

/// Shared external network that Traefik and routed services attach to.
pub const PROXY_NETWORK: &str = hl_core::PROXY_NETWORK;

/// Returns the generated runtime `.env` path for a stack.
#[must_use]
pub fn env_file_path(layout: &PathLayout, stack: &str) -> PathBuf {
    layout.stack_env_file(stack)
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

/// Builds the `networks` mapping that marks the proxy network as external.
#[must_use]
pub fn proxy_network_mapping(name: &str) -> Value {
    json!({ (name): { "external": true } })
}

/// Builds the per-service `env_file` value.
#[must_use]
pub fn service_env_file(layout: &PathLayout, stack_name: &str) -> Value {
    json!([host_path(&env_file_path(layout, stack_name))])
}

/// Returns the upstream Compose file provided by a source tree, if any.
/// Precedence follows `hl_inspect::find_compose_file`: `docker-compose.yml`
/// beats `compose.yml` so onboarding and deployment select the same file.
#[must_use]
pub fn source_compose_file(layout: &PathLayout, stack_name: &str) -> Option<PathBuf> {
    find_compose_file(&layout.stack_source_dir(stack_name))
}
