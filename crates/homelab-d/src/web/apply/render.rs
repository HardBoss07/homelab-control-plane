//! Render-only Compose and scoped environment output for apply without start.

use std::fs;
use std::path::Path;

use hl_core::{Manifest, PathLayout, atomic_write_str, previous_path};
use hl_docker::{ComposeStrategy, override_file_path, render_compose_yaml, standalone_file_path};
use hl_secrets::{StackEnvGuard, VaultData};

use crate::error::{DaemonError, DaemonResult};

/// Writes Compose and scoped `.env` files for one stack.
///
/// The returned guard stays alive until this function returns, so the
/// materialized `.env` file is removed before the caller responds.
pub(super) fn render_stack(
    layout: &PathLayout,
    manifest: &Manifest,
    name: &str,
    vault: &VaultData,
) -> DaemonResult<String> {
    layout.ensure_base_dirs()?;
    layout.ensure_acme_file()?;
    let Some(stack) = manifest.stacks.get(name) else {
        return Err(DaemonError::UnknownStack(name.to_owned()));
    };
    layout.ensure_stack_volume_dirs(name, &stack.volumes)?;
    let (strategy, yaml) = render_compose_yaml(layout, name, stack)?;
    let target = match strategy {
        ComposeStrategy::Override => override_file_path(layout, name),
        ComposeStrategy::Standalone => standalone_file_path(layout, name),
    };
    snapshot_previous(&target)?;
    let directory = target.parent().map(Path::to_path_buf).unwrap_or_default();
    fs::create_dir_all(&directory).map_err(|source| DaemonError::Io {
        path: directory,
        source,
    })?;
    atomic_write_str(&target, &yaml)?;

    let available = vault.stack_values(name);
    let keys: Vec<String> = stack
        .secrets
        .iter()
        .filter(|key| available.is_some_and(|values| values.contains_key(key.as_str())))
        .cloned()
        .collect();
    let plan = hl_inspect::stack_env_plan(layout, name, stack, &keys);
    hl_secrets::materialize_stack_service_envs(layout, name, vault, &plan)?;
    let _guard = StackEnvGuard::new(layout.clone(), name.to_owned());
    Ok(name.to_owned())
}

fn snapshot_previous(target: &Path) -> DaemonResult<()> {
    if !target.is_file() {
        return Ok(());
    }
    let previous = previous_path(target);
    let contents = fs::read(target).map_err(|source| DaemonError::Io {
        path: target.to_path_buf(),
        source,
    })?;
    hl_core::atomic_write(&previous, &contents)?;
    Ok(())
}
