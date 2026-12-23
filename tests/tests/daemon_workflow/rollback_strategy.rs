//! Rollback Compose layout behavior across strategy switches and stray files.

use std::sync::Arc;

use anyhow::Result;
use hl_core::{BuildMode, SourceType};
use homelab_d::{DaemonContext, DaemonState, DeploymentRecord, TriggerSource};
use homelab_tests::TestEnv;

use crate::common::{RecordingDeployer, test_manifest};

#[tokio::test]
async fn rollback_strategy_switch_removes_stale_override_files() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut manifest = test_manifest(true);
    let stack = manifest
        .stacks
        .get_mut("web_app")
        .ok_or_else(|| anyhow::anyhow!("web_app stack missing from test manifest"))?;
    // An image-sourced stack always renders the standalone layout, so the
    // rollback switches away from the stale override layout still on disk.
    stack.source_type = SourceType::Image;
    stack.build_mode = BuildMode::Image;
    std::fs::write(layout.manifest_path(), manifest.to_toml_string()?)?;

    let override_file = hl_docker::override_file_path(layout, "web_app");
    let override_previous = homelab_d::health::previous_path(&override_file);
    if let Some(parent) = override_file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&override_file, "services: stale_override\n")?;
    std::fs::write(&override_previous, "services: older_override\n")?;

    let mut state = DaemonState::load(layout)?;
    state.save_deployment(
        layout,
        "web_app",
        DeploymentRecord {
            image: "ghcr.io/owner/web-app:latest".to_owned(),
            digest: "sha256:old".to_owned(),
            timestamp: 1,
            trigger: TriggerSource::Manual,
        },
    )?;
    state.save_deployment(
        layout,
        "web_app",
        DeploymentRecord {
            image: "ghcr.io/owner/web-app:latest".to_owned(),
            digest: "sha256:new".to_owned(),
            timestamp: 2,
            trigger: TriggerSource::Manual,
        },
    )?;

    let context = DaemonContext::new(
        layout.clone(),
        manifest,
        Arc::new(RecordingDeployer::default()),
    )?;
    let record = context.rollback_stack("web_app", "web", true).await?;
    assert_eq!(record.image, "ghcr.io/owner/web-app@sha256:old");

    let compose = hl_docker::standalone_file_path(layout, "web_app");
    let yaml = std::fs::read_to_string(&compose)?;
    assert!(
        yaml.contains("ghcr.io/owner/web-app@sha256:old"),
        "rollback must pin the recorded digest in the standalone Compose file: {yaml}"
    );
    assert!(
        !override_file.exists(),
        "a strategy switch must remove the stale override Compose file"
    );
    assert!(
        !override_previous.exists(),
        "a strategy switch must remove the stale override snapshot"
    );
    Ok(())
}

#[tokio::test]
async fn rollback_same_strategy_rewrites_in_place_and_drops_stray_files() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let manifest = test_manifest(true);
    std::fs::write(layout.manifest_path(), manifest.to_toml_string()?)?;

    // An upstream Compose file keeps the stack on the override strategy.
    let source_dir = layout.stack_source_dir("web_app");
    std::fs::create_dir_all(&source_dir)?;
    std::fs::write(
        source_dir.join("compose.yml"),
        "services:\n  web:\n    image: nginx\n",
    )?;

    let override_file = hl_docker::override_file_path(layout, "web_app");
    let override_previous = homelab_d::health::previous_path(&override_file);
    let stray_standalone = hl_docker::standalone_file_path(layout, "web_app");
    if let Some(parent) = override_file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&override_file, "services: stale_override\n")?;
    std::fs::write(&override_previous, "services: older_override\n")?;
    std::fs::write(&stray_standalone, "services: stray_standalone\n")?;

    let mut state = DaemonState::load(layout)?;
    state.save_deployment(
        layout,
        "web_app",
        DeploymentRecord {
            image: "ghcr.io/owner/web-app:latest".to_owned(),
            digest: "sha256:old".to_owned(),
            timestamp: 1,
            trigger: TriggerSource::Manual,
        },
    )?;
    state.save_deployment(
        layout,
        "web_app",
        DeploymentRecord {
            image: "ghcr.io/owner/web-app:latest".to_owned(),
            digest: "sha256:new".to_owned(),
            timestamp: 2,
            trigger: TriggerSource::Manual,
        },
    )?;

    let context = DaemonContext::new(
        layout.clone(),
        manifest,
        Arc::new(RecordingDeployer::default()),
    )?;
    let record = context.rollback_stack("web_app", "web", true).await?;
    assert_eq!(record.image, "ghcr.io/owner/web-app@sha256:old");

    let yaml = std::fs::read_to_string(&override_file)?;
    assert!(
        yaml.contains("env_file"),
        "the override Compose file must be re-rendered in place: {yaml}"
    );
    assert!(
        !yaml.contains("stale_override"),
        "the stale override contents must be replaced"
    );
    assert!(
        !stray_standalone.exists(),
        "a stray standalone Compose file must not survive a rollback"
    );
    assert_eq!(
        std::fs::read_to_string(&override_previous)?,
        "services: older_override\n",
        "the rendered file's own snapshot must stay untouched"
    );
    Ok(())
}
