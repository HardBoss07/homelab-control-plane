//! Read-only per-stack runtime plan shared by the CLI and web console.

use std::path::Path;

use hl_core::{PathLayout, StackConfig};
use hl_secrets::VaultData;
use serde::Serialize;

use crate::bind_mounts::missing_bind_dirs;
use crate::error::{DockerError, DockerResult};
use crate::render::yaml::{override_file_path, standalone_file_path};
use crate::render::{ComposeStrategy, render_compose_yaml};

/// Per-stack recreation verdict derived from rendered runtime files.
#[derive(Debug, Clone, Serialize)]
pub struct StackPlan {
    pub stack: String,
    pub compose_changed: bool,
    pub env_changed: bool,
    pub recreate: bool,
    /// Bind source directories under the data root that are missing on the
    /// host and that `apply` creates before `docker compose up`.
    pub missing_bind_dirs: Vec<String>,
}

/// Renders each stack's expected runtime files and compares them to the host.
pub fn plan_stack(
    layout: &PathLayout,
    name: &str,
    stack: &StackConfig,
    vault: &VaultData,
) -> DockerResult<StackPlan> {
    let (strategy, yaml) = render_compose_yaml(layout, name, stack)?;
    let target = match strategy {
        ComposeStrategy::Override => override_file_path(layout, name),
        ComposeStrategy::Standalone => standalone_file_path(layout, name),
    };
    let compose_changed = read(&target)?.as_deref() != Some(yaml.as_str());
    let env_changed = env_changed(layout, name, stack, vault)?;
    // The rendered Compose file lives in the runtime stack directory, so
    // that directory is the base for resolving relative bind sources.
    let base_dir = target.parent().unwrap_or(Path::new("/"));
    let missing_bind_dirs = missing_bind_dirs(layout, &yaml, base_dir)?;
    Ok(StackPlan {
        stack: name.to_owned(),
        compose_changed,
        env_changed,
        recreate: compose_changed || env_changed,
        missing_bind_dirs,
    })
}

/// Computes plans for every supplied stack in manifest order.
pub fn plan_stacks<'a, I>(
    layout: &PathLayout,
    stacks: I,
    vault: &VaultData,
) -> DockerResult<Vec<StackPlan>>
where
    I: IntoIterator<Item = (&'a str, &'a StackConfig)>,
{
    stacks
        .into_iter()
        .map(|(name, stack)| plan_stack(layout, name, stack, vault))
        .collect()
}

/// Compares service-scoped `.env` files on disk with the vault expectation.
///
/// Scoped `.env` files are deploy-time artifacts: apply re-materializes them
/// from the vault and the guard removes the stack directory after every
/// compose run. Missing files are the steady state and never count as drift;
/// only a present file whose contents differ is drift.
fn env_changed(
    layout: &PathLayout,
    name: &str,
    stack: &StackConfig,
    vault: &VaultData,
) -> DockerResult<bool> {
    let values = vault.stack_values(name);
    let entries: Vec<_> = stack
        .secrets
        .iter()
        .filter_map(|key| {
            values
                .and_then(|map| map.get(key))
                .map(|value| (key.clone(), value.clone()))
        })
        .collect();
    let keys: Vec<String> = entries.iter().map(|(key, _)| key.clone()).collect();
    let plan = hl_inspect::stack_env_plan(layout, name, stack, &keys);
    for (service, service_keys) in &plan {
        let Some(actual) = read(&layout.service_env_file(name, service))? else {
            continue;
        };
        let selected: Vec<_> = entries
            .iter()
            .filter(|(key, _)| service_keys.iter().any(|selected| selected == key))
            .cloned()
            .collect();
        let expected = hl_secrets::render_env_file(&selected)?;
        if actual != expected {
            return Ok(true);
        }
    }
    if let Some(actual) = read(&layout.stack_env_file(name))? {
        let expected = hl_secrets::render_env_file(&entries)?;
        if actual != expected {
            return Ok(true);
        }
    }
    if let Ok(dir_entries) = std::fs::read_dir(layout.stack_env_dir(name)) {
        for entry in dir_entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if !file_type.is_file() {
                continue;
            }
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("env") {
                continue;
            }
            let Some(service) = path
                .file_name()
                .and_then(|file_name| file_name.to_str())
                .and_then(|file_name| file_name.strip_suffix(".env"))
            else {
                continue;
            };
            if !plan.contains_key(service) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Reads a runtime file. A missing file is the steady state; other I/O
/// failures propagate instead of being mistaken for a missing file.
fn read(path: &Path) -> DockerResult<Option<String>> {
    match std::fs::read_to_string(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(DockerError::Io {
            path: path.to_owned(),
            source: error,
        }),
        Ok(text) => Ok(Some(text)),
    }
}
