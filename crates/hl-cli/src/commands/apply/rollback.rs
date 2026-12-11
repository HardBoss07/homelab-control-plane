//! Digest-aware rollback: state lookup, pinned re-render, and restart.

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use hl_core::{BuildMode, PathLayout, atomic_write_str};
use hl_docker::{
    ComposeAction, ComposeStrategy, DockerEngine, choose_strategy, invocation_for_stack,
    render_compose_yaml, run_compose,
};
use homelab_d::{
    AuditEvent, AuditKind, DaemonState, DeploymentRecord, TriggerSource, clock::now_unix,
};

use crate::prompts::Prompt;
use crate::util::read_manifest;

use super::previous_path;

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
        homelab_d::checkout(layout, stack, &record.digest).await?;
    } else {
        reverted.image = Some(homelab_d::pinned_image(&record));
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

    let engine = DockerEngine::connect_local()?;
    engine.ensure_default_proxy_network().await?;
    let standalone = matches!(
        choose_strategy(layout, stack, &reverted),
        ComposeStrategy::Standalone
    );
    let invocation = invocation_for_stack(layout, stack, standalone);
    run_compose(&invocation, ComposeAction::Up).await?;
    prompt.message(&format!("Restarted stack '{stack}'."))?;

    let mut state = DaemonState::load(layout)?;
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
    state.save(layout)?;
    homelab_d::AuditLogger::for_layout(layout).append(
        &AuditEvent::new(
            AuditKind::Rollback,
            Some(stack.to_owned()),
            "CLI rollback to recorded digest".to_owned(),
        )
        .with_actor("hl-cli"),
    )?;
    Ok(())
}

fn rollback_record(layout: &PathLayout, stack: &str) -> Result<Option<DeploymentRecord>> {
    let state = DaemonState::load(layout)?;
    Ok(state
        .rollback_target(stack)
        .or_else(|| state.previous_record(stack))
        .cloned())
}

pub(super) fn restore_candidate(layout: &PathLayout, stack: &str) -> Option<PathBuf> {
    [
        hl_docker::override_file_path(layout, stack),
        hl_docker::standalone_file_path(layout, stack),
    ]
    .into_iter()
    .find(|target| previous_path(target).is_file())
}
