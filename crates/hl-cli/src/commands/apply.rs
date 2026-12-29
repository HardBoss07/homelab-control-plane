use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use hl_core::{Manifest, PathLayout, atomic_write_str, previous_path};
use hl_docker::{
    ComposeAction, ComposeStrategy, DockerEngine, choose_strategy, ensure_bind_mount_dirs,
    invocation_for_stack, override_file_path, render_compose_yaml, run_compose,
    standalone_file_path,
};
use hl_secrets::{StackEnvGuard, VaultData};

use super::vault::load_vault_optional;
use crate::prompts::Prompt;
use crate::util::read_manifest;

mod health;
mod rollback;

pub use health::{format_metric, run_status};
pub use rollback::{checkout_commit, run_rollback};

/// Summary of a local runtime reconciliation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyReport {
    pub stacks: Vec<String>,
    pub env_files: usize,
    pub warnings: Vec<String>,
}

/// Renders Compose files, scoped `.env` files, and `dynamic.yml` without touching containers.
pub fn render_runtime(
    layout: &PathLayout,
    manifest: &Manifest,
    vault: &VaultData,
) -> Result<ApplyReport> {
    let result = render_runtime_files(layout, manifest, vault);
    if result.is_err() {
        for name in manifest.stacks.keys() {
            let _ = hl_secrets::remove_stack_env(layout, name);
        }
    }
    result
}

fn render_runtime_files(
    layout: &PathLayout,
    manifest: &Manifest,
    vault: &VaultData,
) -> Result<ApplyReport> {
    layout.ensure_base_dirs()?;
    layout.ensure_acme_file()?;
    let mut stacks = Vec::new();
    let mut env_files = 0;
    let mut warnings = Vec::new();

    for (name, stack) in &manifest.stacks {
        layout.ensure_stack_volume_dirs(name, &stack.volumes)?;
        let (strategy, yaml) = render_compose_yaml(layout, name, stack)?;
        let target = match strategy {
            ComposeStrategy::Override => override_file_path(layout, name),
            ComposeStrategy::Standalone => standalone_file_path(layout, name),
        };
        snapshot_previous(&target)?;
        let dir = target.parent().map(Path::to_path_buf).unwrap_or_default();
        fs::create_dir_all(&dir).with_context(|| format!("failed to create {}", dir.display()))?;
        atomic_write_str(&target, &yaml)?;

        let mut keys = Vec::new();
        if let Some(values) = vault.stack_values(name) {
            keys = stack
                .secrets
                .iter()
                .filter(|key| values.contains_key(*key))
                .cloned()
                .collect::<Vec<_>>();
            if keys.len() != stack.secrets.len() {
                warnings.push(format!(
                    "stack '{name}' is missing {} vault secret key(s)",
                    stack.secrets.len() - keys.len()
                ));
            }
        } else if !stack.secrets.is_empty() {
            warnings.push(format!(
                "stack '{name}' is missing {} vault secret key(s)",
                stack.secrets.len()
            ));
        }
        let plan = hl_inspect::stack_env_plan(layout, name, stack, &keys);
        let env_paths = hl_secrets::materialize_stack_service_envs(layout, name, vault, &plan)?;
        env_files += env_paths.len();
        stacks.push(name.clone());
    }

    hl_ingress::finalize_core_ingress(layout, manifest, vault)?;
    Ok(ApplyReport {
        stacks,
        env_files,
        warnings,
    })
}

/// Reconciles local runtime files and starts every stack unless `no_start` is set.
pub async fn run_apply(layout: &PathLayout, prompt: &mut dyn Prompt, no_start: bool) -> Result<()> {
    let manifest = read_manifest(layout)?;
    let vault = load_vault_optional(layout)?;

    let report = render_runtime(layout, &manifest, &vault)?;
    let _env_guards: Vec<StackEnvGuard> = manifest
        .stacks
        .keys()
        .map(|name| StackEnvGuard::new(layout.clone(), name.clone()))
        .collect();
    for warning in &report.warnings {
        prompt.message(warning)?;
    }
    prompt.message(&format!(
        "Rendered {} stack(s), {} scoped .env file(s), and Traefik dynamic.yml.",
        report.stacks.len(),
        report.env_files
    ))?;
    // Sync the manifest-derived desired state to Cloudflare so local files
    // and remote tunnel, DNS, and Access config never diverge.
    let summary =
        crate::commands::ingress_sync::sync(layout, &manifest, &vault, prompt, true).await?;
    crate::commands::ingress_sync::ensure_under_attack_exemption(&manifest, &vault, prompt).await?;
    if let Some(summary) = &summary
        && summary.cloudflared_config_changed
        && !no_start
    {
        crate::commands::ingress_sync::reload_cloudflared(layout, &manifest, prompt).await?;
    }
    if no_start {
        return Ok(());
    }

    let engine = DockerEngine::connect_local()?;
    if let Some(id) = engine
        .ensure_proxy_network(&manifest.node.proxy_network)
        .await?
    {
        prompt.message(&format!(
            "Created Docker network '{}' (id {}).",
            manifest.node.proxy_network, id
        ))?;
    }
    for (name, stack) in &manifest.stacks {
        let standalone = matches!(
            choose_strategy(layout, name, stack),
            ComposeStrategy::Standalone
        );
        let invocation = invocation_for_stack(layout, name, standalone);
        let created = ensure_bind_mount_dirs(layout, &invocation)?;
        if !created.is_empty() {
            prompt.message(&format!(
                "Created {} bind mount source director{} for stack '{name}'.",
                created.len(),
                if created.len() == 1 { "y" } else { "ies" }
            ))?;
        }
        run_compose(&invocation, ComposeAction::Up).await?;
        hl_secrets::remove_stack_env(layout, name)?;
        prompt.message(&format!("Started stack '{name}'."))?;
    }
    health::print_health_summary(&engine, &manifest, prompt).await?;
    Ok(())
}

/// Copies the current Compose file to a `.previous` sibling when it already exists.
pub fn restore_previous(layout: &PathLayout, stack: &str) -> Result<PathBuf> {
    let candidate = rollback::restore_candidate(layout, stack).with_context(|| {
        format!("stack '{stack}' has no previous Compose snapshot to roll back to")
    })?;
    let previous = previous_path(&candidate);
    fs::copy(&previous, &candidate)
        .with_context(|| format!("failed to restore {}", candidate.display()))?;
    Ok(candidate)
}

fn snapshot_previous(target: &Path) -> Result<()> {
    if target.is_file() {
        let previous = previous_path(target);
        fs::copy(target, &previous)
            .with_context(|| format!("failed to snapshot {}", target.display()))?;
    }
    Ok(())
}
