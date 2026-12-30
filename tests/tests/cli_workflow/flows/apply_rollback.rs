use std::path::PathBuf;

use anyhow::Result;
use hl_cli::commands::{add, apply};
use hl_core::Manifest;
use homelab_d::{DaemonState, DeploymentRecord, TriggerSource};

use crate::common::{Reply, ScriptedPrompt, add_script, initialized};

#[tokio::test]
async fn apply_snapshots_previous_and_rollback_restores_it() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let mut prompt = add_script();
    add::run(layout, &mut prompt).await?;
    let manifest = Manifest::from_toml_str(&std::fs::read_to_string(layout.manifest_path())?)?;
    let identity = hl_cli::identity::load_identity(layout)?;
    let vault = hl_secrets::load_vault(layout, &identity)?;

    apply::render_runtime(layout, &manifest, &vault)?;
    let compose = hl_docker::standalone_file_path(layout, "media");
    std::fs::write(&compose, b"sentinel: true\n")?;

    apply::render_runtime(layout, &manifest, &vault)?;
    assert_ne!(std::fs::read(&compose)?, b"sentinel: true\n");

    let restored: PathBuf = apply::restore_previous(layout, "media")?;
    assert_eq!(restored, compose);
    assert_eq!(std::fs::read(&compose)?, b"sentinel: true\n");
    Ok(())
}

#[tokio::test]
async fn rollback_pins_the_recorded_digest_from_state() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let mut prompt = add_script();
    add::run(layout, &mut prompt).await?;

    let mut state = DaemonState::load(layout)?;
    state.save_deployment(
        layout,
        "media",
        DeploymentRecord {
            image: "ghcr.io/jellyfin/jellyfin:10".to_owned(),
            digest: "ghcr.io/jellyfin/jellyfin@sha256:previous".to_owned(),
            timestamp: 1,
            trigger: TriggerSource::Manual,
        },
    )?;
    state.save_deployment(
        layout,
        "media",
        DeploymentRecord {
            image: "ghcr.io/jellyfin/jellyfin:11".to_owned(),
            digest: "ghcr.io/jellyfin/jellyfin@sha256:latest".to_owned(),
            timestamp: 2,
            trigger: TriggerSource::Webhook,
        },
    )?;

    let mut prompt = ScriptedPrompt::new(Vec::new());
    apply::run_rollback(layout, &mut prompt, "media", true).await?;

    let compose = std::fs::read_to_string(hl_docker::standalone_file_path(layout, "media"))?;
    assert!(
        compose.contains("ghcr.io/jellyfin/jellyfin@sha256:previous"),
        "rollback must pin the recorded digest, got:\n{compose}"
    );
    assert!(prompt.messages().contains("Pinned stack 'media'"));
    Ok(())
}

#[tokio::test]
async fn add_apply_confirmation_creates_stack_volume_directory() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(1),
        Reply::Select(1),
        Reply::Text("media".into()),
        Reply::Multi(vec![0]),
        Reply::Select(0),
        Reply::Confirm(true),
        Reply::Select(2),
        Reply::Text("media".into()),
        Reply::Confirm(true),
        Reply::Text(String::new()),
        Reply::Confirm(true),
        Reply::Multi(vec![0]),
        Reply::Text(String::new()),
        Reply::Text(String::new()),
        Reply::Confirm(true),
        Reply::Confirm(true),
        Reply::Confirm(true),
        Reply::Confirm(true),
    ]);
    // Container startup fails when no Docker Engine is reachable, but render
    // creates the stack volume directories before that step.
    let _ = add::run(layout, &mut prompt).await;
    assert!(
        layout.stack_data_dir("media").join("cache").is_dir(),
        "confirming apply in hl-cli add must render and create stack volume directories"
    );
    assert!(
        prompt
            .messages()
            .contains("Rendered 1 stack(s), 1 scoped .env file(s), and Traefik dynamic.yml.")
    );
    Ok(())
}

#[test]
fn post_deploy_guidance_mentions_first_boot_502_dns_and_health_none() {
    let guidance = add::POST_DEPLOY_GUIDANCE;
    assert!(guidance.contains("1-2+ minutes"));
    assert!(guidance.contains("502 Bad Gateway"));
    assert!(guidance.contains("DNS"));
    assert!(guidance.contains("health=none"));
    assert!(guidance.contains("HEALTHCHECK"));
}

#[tokio::test]
async fn add_group_redo_reasks_only_the_rejected_group() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(1),
        Reply::Select(1),
        Reply::Text("media".into()),
        Reply::Multi(vec![0]),
        Reply::Select(0),
        Reply::Confirm(false),
        Reply::Select(1),
        Reply::Select(1),
        Reply::Text("media".into()),
        Reply::Multi(vec![0]),
        Reply::Select(0),
        Reply::Confirm(true),
        Reply::Select(2),
        Reply::Text("media".into()),
        Reply::Confirm(true),
        Reply::Text(String::new()),
        Reply::Confirm(true),
        Reply::Multi(vec![0]),
        Reply::Text(String::new()),
        Reply::Text(String::new()),
        Reply::Confirm(true),
        Reply::Confirm(false),
        Reply::Confirm(true),
        Reply::Confirm(false),
    ]);
    add::run(layout, &mut prompt).await?;

    let messages = prompt.messages();
    assert_eq!(
        messages.matches("Step summary: basics and source").count(),
        2,
        "rejecting a group must re-prompt its summary after redoing the steps"
    );
    assert_eq!(
        messages
            .matches("Step summary: exposure and ingress")
            .count(),
        1
    );
    let manifest = Manifest::from_toml_str(&std::fs::read_to_string(layout.manifest_path())?)?;
    assert!(manifest.stacks.contains_key("media"));
    Ok(())
}
