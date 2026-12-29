//! Digest-aware rollback: state lookup, pinned re-render, and restart.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use hl_core::{
    BuildMode, PathLayout, atomic_write_str, is_object_id, previous_path, validate_revision,
};
use hl_docker::{
    ComposeAction, ComposeStrategy, DockerEngine, choose_strategy, invocation_for_stack,
    render_compose_yaml, run_compose,
};
use hl_ipc::{
    AuditEvent, AuditKind, AuditLogger, DaemonState, DeploymentRecord, TriggerSource, now_unix,
    pinned_image,
};

use crate::commands::vault::load_vault_optional;
use crate::error::CliError;
use crate::prompts::Prompt;
use crate::util::read_manifest;

/// Rolls a stack back to the last recorded digest and optionally restarts it.
pub async fn run_rollback(
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
    stack: &str,
    no_start: bool,
) -> Result<()> {
    let manifest = read_manifest(layout)?;
    let config = manifest
        .stacks
        .get(stack)
        .cloned()
        .with_context(|| format!("stack '{stack}' is not defined in homelab.toml"))?;

    let record = rollback_record(layout, stack)?;
    if let Some(target) = restore_candidate(layout, stack) {
        let previous = previous_path(&target);
        fs::copy(&previous, &target)
            .with_context(|| format!("failed to restore {}", target.display()))?;
        prompt.message(&format!("Restored {}", target.display()))?;
    }

    let Some(record) = record else {
        bail!("stack '{stack}' has no recorded deployment digest to roll back to");
    };
    let mut reverted = config.clone();
    if matches!(config.build_mode, BuildMode::Local) {
        checkout_commit(layout, stack, &record.digest).await?;
    } else {
        reverted.image = Some(pinned_image(&record));
    }

    let (strategy, yaml) = render_compose_yaml(layout, stack, &reverted)?;
    let target = match strategy {
        ComposeStrategy::Override => hl_docker::override_file_path(layout, stack),
        ComposeStrategy::Standalone => hl_docker::standalone_file_path(layout, stack),
    };
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    atomic_write_str(&target, &yaml)?;
    prompt.message(&format!(
        "Pinned stack '{stack}' to {} digest {}.",
        record.image, record.digest
    ))?;

    if no_start {
        return Ok(());
    }

    let vault = load_vault_optional(layout)?;
    let values = vault.stack_values(stack);
    let keys: Vec<String> = config
        .secrets
        .iter()
        .filter(|key| values.is_some_and(|values| values.contains_key(key.as_str())))
        .cloned()
        .collect();
    let plan = hl_inspect::stack_env_plan(layout, stack, &config, &keys);
    hl_secrets::materialize_stack_service_envs(layout, stack, &vault, &plan)?;
    let _env_guard = hl_secrets::StackEnvGuard::new(layout.clone(), stack.to_owned());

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
    let standalone = matches!(
        choose_strategy(layout, stack, &reverted),
        ComposeStrategy::Standalone
    );
    let invocation = invocation_for_stack(layout, stack, standalone);
    run_compose(&invocation, ComposeAction::Up).await?;
    hl_secrets::remove_stack_env(layout, stack)?;
    prompt.message(&format!("Restarted stack '{stack}'."))?;

    let mut state = DaemonState::load(layout).map_err(CliError::from)?;
    state.record_deployment(
        stack,
        DeploymentRecord {
            image: record.image,
            digest: record.digest,
            timestamp: now_unix(),
            trigger: TriggerSource::Rollback,
        },
    );
    state.take_rollback_target(stack);
    state.save(layout).map_err(CliError::from)?;
    AuditLogger::for_layout(layout)
        .append(
            &AuditEvent::new(
                AuditKind::Rollback,
                Some(stack.to_owned()),
                "CLI rollback to recorded digest".to_owned(),
            )
            .with_actor("hl-cli"),
        )
        .map_err(CliError::from)?;
    Ok(())
}

fn rollback_record(layout: &PathLayout, stack: &str) -> Result<Option<DeploymentRecord>> {
    let state = DaemonState::load(layout).map_err(CliError::from)?;
    Ok(state
        .rollback_target(stack)
        .or_else(|| state.previous_record(stack))
        .cloned())
}

/// Checks out a recorded commit in the stack source checkout.
///
/// Rejects empty, whitespace, and flag-like revision strings, resolves the
/// revision to a commit object, and checks out the resolved object id detached.
pub async fn checkout_commit(layout: &PathLayout, stack: &str, commit: &str) -> Result<()> {
    let directory = layout.stack_source_dir(stack);
    if !directory.is_dir() {
        bail!("source directory {} does not exist", directory.display());
    }
    let commit = validate_revision(commit)?;
    let revision = format!("{commit}^{{commit}}");
    let oid = run_git(
        &directory,
        &["rev-parse", "--verify", "--end-of-options", &revision],
    )
    .await?;
    if !is_object_id(&oid) {
        bail!("git rev-parse returned an invalid object id for commit '{commit}'");
    }
    run_git(&directory, &["checkout", "--force", "--detach", &oid]).await?;
    Ok(())
}

async fn run_git(directory: &Path, args: &[&str]) -> Result<String> {
    let output = tokio::process::Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .output()
        .await
        .context("failed to spawn git")?;
    if !output.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

pub(super) fn restore_candidate(layout: &PathLayout, stack: &str) -> Option<PathBuf> {
    [
        hl_docker::override_file_path(layout, stack),
        hl_docker::standalone_file_path(layout, stack),
    ]
    .into_iter()
    .find(|target| previous_path(target).is_file())
}
