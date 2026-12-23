//! Read-only per-stack runtime plan shared by the CLI and web console.

use std::path::Path;

use hl_core::{PathLayout, StackConfig};
use hl_secrets::VaultData;
use serde::Serialize;

use crate::bind_mounts::missing_bind_dirs;
use crate::error::DockerResult;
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
    let compose_changed = read(&target).as_deref() != Some(yaml.as_str());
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

/// Compares the scoped `.env` on disk with the vault-rendered expectation.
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
    let expected = hl_secrets::render_env_file(&entries)?;
    let target = layout.stack_env_file(name);
    Ok(read(&target).as_deref() != Some(expected.as_str()))
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}
