use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use hl_core::{BYTES_PER_MIB, Manifest, PathLayout, atomic_write_str};
use hl_docker::{
    ComposeAction, ComposeStrategy, DockerEngine, choose_strategy, invocation_for_stack,
    override_file_path, render_compose_yaml, run_compose, standalone_file_path,
};
use hl_ingress::{DriftStatus, check_local_drift};
use hl_secrets::{StackEnvGuard, VaultData};

use crate::identity::load_identity;
use crate::prompts::Prompt;
use crate::util::read_manifest;

mod rollback;

pub use rollback::{checkout_commit, run_rollback};

/// Summary of a local runtime reconciliation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyReport {
    pub stacks: Vec<String>,
    pub env_files: usize,
    pub warnings: Vec<String>,
}

/// Loads the vault when it exists and returns an empty vault otherwise.
///
/// A missing `vault.age` must not require an age identity, so the identity
/// load stays inside the existing-vault branch.
fn load_vault(layout: &PathLayout) -> Result<VaultData> {
    if !layout.vault_path().is_file() {
        return Ok(VaultData::new());
    }
    let identity = load_identity(layout)?;
    Ok(hl_secrets::load_vault_or_default(layout, &identity)?)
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
        hl_secrets::materialize_stack_env(layout, name, vault, &keys)?;
        env_files += 1;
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
    let vault = load_vault(layout)?;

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
    if no_start {
        return Ok(());
    }

    let engine = DockerEngine::connect_local()?;
    engine
        .ensure_proxy_network(&manifest.node.proxy_network)
        .await?;
    for (name, stack) in &manifest.stacks {
        let standalone = matches!(
            choose_strategy(layout, name, stack),
            ComposeStrategy::Standalone
        );
        let invocation = invocation_for_stack(layout, name, standalone);
        run_compose(&invocation, ComposeAction::Up).await?;
        hl_secrets::remove_stack_env(layout, name)?;
        prompt.message(&format!("Started stack '{name}'."))?;
    }
    Ok(())
}

/// Prints manifest, drift, and container health status.
pub async fn run_status(layout: &PathLayout, prompt: &mut dyn Prompt) -> Result<()> {
    let manifest = read_manifest(layout)?;
    prompt.message(&format!(
        "Node {} | {} | tailscale {}",
        manifest.node.name, manifest.node.domain, manifest.node.tailscale_ip
    ))?;
    prompt.message(&format!("Stacks: {}", manifest.stacks.len()))?;

    let drift = check_local_drift(layout, &manifest)?;
    let drift_label = match &drift {
        DriftStatus::InSync { .. } => "in sync",
        DriftStatus::Missing { .. } => "missing",
        DriftStatus::Drifted { .. } => "drifted",
    };
    prompt.message(&format!("Traefik dynamic.yml: {drift_label}"))?;
    for name in manifest.stacks.keys() {
        let previous = rollback::restore_candidate(layout, name).is_some();
        prompt.message(&format!(
            "  {name}: rollback snapshot {}",
            if previous { "available" } else { "none" }
        ))?;
    }

    let engine = match DockerEngine::connect_local() {
        Ok(engine) => engine,
        Err(error) => {
            prompt.message(&format!("Docker Engine unavailable: {error}"))?;
            return Ok(());
        }
    };
    for name in manifest.stacks.keys() {
        match engine.stack_metrics(name).await {
            Ok(metrics) if metrics.is_empty() => {
                prompt.message(&format!("  {name}: no containers"))?;
            }
            Ok(metrics) => {
                for metric in metrics {
                    prompt.message(&format!(
                        "  {}: {} health={} cpu={:.1}% mem={} MiB",
                        metric.name,
                        metric.status,
                        metric.health.as_deref().unwrap_or("none"),
                        metric.cpu_percent,
                        metric.memory_bytes / BYTES_PER_MIB
                    ))?;
                }
            }
            Err(error) => prompt.message(&format!("  {name}: {error}"))?,
        }
    }
    Ok(())
}

/// Copies the current Compose file to a `.previous` sibling when it already exists.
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

fn previous_path(target: &Path) -> PathBuf {
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("compose.yml");
    target.with_file_name(format!("{name}.previous"))
}
