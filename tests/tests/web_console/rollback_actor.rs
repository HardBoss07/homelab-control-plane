//! Rollback actor header sanitization: control characters are stripped and
//! the value is capped at 64 characters, mirroring the daemon input rules.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use hl_secrets::{TotpSeed, VaultIdentity};
use homelab_d::{DaemonState, DeploymentRecord, TriggerSource, clock::now_unix};
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{ImageDeployer, app, call, context, manifest, request};

#[tokio::test]
async fn rollback_actor_header_strips_controls_and_caps_length() -> Result<()> {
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

    let code = seed.generate_code(&manifest().node.name, "admin", now_unix())?;
    let mut builder = request(
        "POST",
        "/api/rollback/web_app",
        Some("test-token"),
        Some(json!({ "code": code })),
    )?;
    // A tab is a control character and the suffix exceeds the 64 char cap.
    let raw = format!("ali\tce{}", "b".repeat(80));
    builder
        .headers_mut()
        .insert("x-homelab-actor", raw.parse()?);
    let (status, body) = call(&app, builder).await?;
    assert_eq!(status, StatusCode::OK);

    let actor = body["actor"]
        .as_str()
        .context("actor missing from response")?;
    assert_eq!(actor, format!("alice{}", "b".repeat(59)));
    assert_eq!(actor.chars().count(), 64);
    assert!(
        !actor.chars().any(|character| character.is_control()),
        "control characters must be stripped from the actor"
    );

    let audit = homelab_d::AuditLogger::for_layout(layout).read_all()?;
    let event = audit
        .iter()
        .find(|event| event.kind == homelab_d::AuditKind::Rollback)
        .ok_or_else(|| anyhow::anyhow!("rollback audit event missing"))?;
    assert_eq!(event.actor.as_deref(), Some(actor));
    Ok(())
}
