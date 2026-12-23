use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use hl_core::{BuildMode, SourceType};
use hl_secrets::{TotpSeed, VaultIdentity};
use homelab_d::{DaemonContext, DaemonState, DeploymentRecord, TriggerSource, clock::now_unix};
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{ImageDeployer, app, call, context, manifest, request};

#[tokio::test]
async fn rollback_requires_valid_totp_and_audits_actor() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    let seed = TotpSeed::generate();
    hl_secrets::store_totp(layout, &identity, &seed)?;
    std::fs::write(layout.manifest_path(), manifest().to_toml_string()?)?;

    let mut state = DaemonState::load(layout)?;
    state.save_deployment(
        layout,
        "web_app",
        DeploymentRecord {
            image: "ghcr.io/owner/old:latest".to_owned(),
            digest: "sha256:old".to_owned(),
            timestamp: 1,
            trigger: TriggerSource::Manual,
        },
    )?;
    state.save_deployment(
        layout,
        "web_app",
        DeploymentRecord {
            image: "ghcr.io/owner/new:latest".to_owned(),
            digest: "sha256:new".to_owned(),
            timestamp: 2,
            trigger: TriggerSource::Manual,
        },
    )?;

    let deployer = Arc::new(ImageDeployer::default());
    let app = app(context(&env, deployer.clone())?);

    let (status, _) = call(
        &app,
        request(
            "POST",
            "/api/rollback/web_app",
            Some("test-token"),
            Some(json!({ "code": "000000" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let code = seed.generate_code(&manifest().node.name, "admin", now_unix())?;
    let mut builder = request(
        "POST",
        "/api/rollback/web_app",
        Some("test-token"),
        Some(json!({ "code": code })),
    )?;
    builder
        .headers_mut()
        .insert("x-homelab-actor", "alice".parse()?);
    let (status, body) = call(&app, builder).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["rollback"], true);
    assert_eq!(body["actor"], "alice");
    assert_eq!(body["image"], "ghcr.io/owner/old@sha256:old");

    let audit = homelab_d::AuditLogger::for_layout(layout).read_all()?;
    let event = audit
        .iter()
        .find(|event| event.kind == homelab_d::AuditKind::Rollback)
        .ok_or_else(|| anyhow::anyhow!("rollback audit event missing"))?;
    assert_eq!(event.actor.as_deref(), Some("alice"));
    Ok(())
}

#[tokio::test]
async fn rollback_no_start_restores_and_pins_without_starting_containers() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    let seed = TotpSeed::generate();
    hl_secrets::store_totp(layout, &identity, &seed)?;

    let mut config = manifest();
    let stack = config
        .stacks
        .get_mut("web_app")
        .context("web_app stack missing from fixture")?;
    stack.source_type = SourceType::Image;
    stack.build_mode = BuildMode::Image;
    std::fs::write(layout.manifest_path(), config.to_toml_string()?)?;

    let mut state = DaemonState::load(layout)?;
    state.save_deployment(
        layout,
        "web_app",
        DeploymentRecord {
            image: "ghcr.io/owner/old:latest".to_owned(),
            digest: "sha256:old".to_owned(),
            timestamp: 1,
            trigger: TriggerSource::Manual,
        },
    )?;
    state.save_deployment(
        layout,
        "web_app",
        DeploymentRecord {
            image: "ghcr.io/owner/new:latest".to_owned(),
            digest: "sha256:new".to_owned(),
            timestamp: 2,
            trigger: TriggerSource::Manual,
        },
    )?;

    let compose = hl_docker::standalone_file_path(layout, "web_app");
    if let Some(parent) = compose.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let previous = homelab_d::health::previous_path(&compose);
    std::fs::write(&compose, "services: {}\n")?;
    std::fs::write(&previous, "services:\n  web:\n    image: previous\n")?;

    let deployer = Arc::new(ImageDeployer::default());
    let context = DaemonContext::new(layout.clone(), config, deployer.clone())?;
    let app = app(context);

    let code = seed.generate_code(&manifest().node.name, "admin", now_unix())?;
    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/rollback/web_app",
            Some("test-token"),
            Some(json!({ "code": code, "no_start": true })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "rollback response: {body}");
    assert_eq!(body["rollback"], true);
    assert_eq!(body["no_start"], true);
    assert_eq!(body["image"], "ghcr.io/owner/old@sha256:old");
    assert_eq!(body["digest"], "sha256:old");

    let yaml = std::fs::read_to_string(&compose)?;
    assert!(
        yaml.contains("ghcr.io/owner/old@sha256:old"),
        "rollback must pin the recorded digest in Compose: {yaml}"
    );
    let images = deployer
        .images
        .lock()
        .map_err(|_| anyhow::anyhow!("deployer image lock poisoned"))?;
    assert!(
        images.is_empty(),
        "no_start rollback must not invoke the deployer"
    );
    let stops = deployer
        .stops
        .lock()
        .map_err(|_| anyhow::anyhow!("deployer stop lock poisoned"))?;
    assert!(
        stops.is_empty(),
        "no_start rollback must not stop or start containers"
    );
    let reloaded = DaemonState::load(layout)?;
    assert_eq!(
        reloaded.history("web_app").len(),
        2,
        "no_start rollback must not record a new deployment"
    );
    let audit = homelab_d::AuditLogger::for_layout(layout).read_all()?;
    assert!(
        audit
            .iter()
            .any(|event| event.kind == homelab_d::AuditKind::Rollback
                && event.actor.as_deref() == Some("web")),
        "no_start rollback must be audited with the sanitized actor"
    );
    Ok(())
}
