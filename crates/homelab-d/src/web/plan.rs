//! Read-only apply plan: per-stack compose drift and missing bind mounts.

use std::path::Path;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use hl_core::{PathLayout, StackConfig};
use hl_secrets::VaultData;
use serde_json::{Value, json};

use super::{ApiError, WebState};
use crate::error::DaemonError;

pub(super) async fn build(State(state): State<Arc<WebState>>) -> Result<Json<Value>, ApiError> {
    let manifest = state.context.manifest_snapshot().await;
    let context = Arc::clone(&state.context);
    let layout = state.layout().clone();
    let stacks: Vec<(String, StackConfig)> = manifest
        .stacks
        .iter()
        .map(|(name, config)| (name.clone(), config.clone()))
        .collect();
    let plans = tokio::task::spawn_blocking(move || {
        context.with_vault_value(|vault| plan_stacks(&layout, &stacks, vault))?
    })
    .await
    .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?
    .map_err(ApiError::from)?;
    let changed = plans
        .iter()
        .any(|plan| plan["recreate"].as_bool() == Some(true));
    Ok(Json(json!({ "changed": changed, "stacks": plans })))
}

/// Renders each stack's expected runtime files and compares them to the host.
fn plan_stacks(
    layout: &PathLayout,
    stacks: &[(String, StackConfig)],
    vault: &VaultData,
) -> Result<Vec<Value>, DaemonError> {
    let mut plans = Vec::new();
    for (name, stack) in stacks {
        let (strategy, yaml) = hl_docker::render_compose_yaml(layout, name, stack)?;
        let target = match strategy {
            hl_docker::ComposeStrategy::Override => hl_docker::override_file_path(layout, name),
            hl_docker::ComposeStrategy::Standalone => hl_docker::standalone_file_path(layout, name),
        };
        let compose_changed =
            std::fs::read_to_string(&target).ok().as_deref() != Some(yaml.as_str());
        let env_changed = env_changed(layout, name, stack, vault)?;
        let base_dir = target.parent().unwrap_or(Path::new("/"));
        let missing_bind_dirs = hl_docker::missing_bind_dirs(layout, &yaml, base_dir)?;
        plans.push(json!({
            "stack": name,
            "compose_changed": compose_changed,
            "env_changed": env_changed,
            "recreate": compose_changed || env_changed,
            "missing_bind_dirs": missing_bind_dirs,
        }));
    }
    Ok(plans)
}

/// Compares the scoped `.env` on disk with the vault-rendered expectation.
fn env_changed(
    layout: &PathLayout,
    name: &str,
    stack: &StackConfig,
    vault: &VaultData,
) -> Result<bool, DaemonError> {
    let values = vault.stack_values(name);
    let entries: Vec<(String, String)> = stack
        .secrets
        .iter()
        .filter_map(|key| {
            values
                .and_then(|map| map.get(key))
                .map(|value| (key.clone(), value.to_string()))
        })
        .collect();
    let expected = hl_secrets::render_env_file(&entries)?;
    let target = layout.stack_env_file(name);
    Ok(std::fs::read_to_string(&target).ok().as_deref() != Some(expected.as_str()))
}
