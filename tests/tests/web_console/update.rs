//! Manual update endpoint: auth, stack validation, TOTP gating, and actor audit.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::Router;
use axum::http::StatusCode;
use hl_core::{Manifest, UpdateMode, UpdatePolicy};
use hl_secrets::{TotpSeed, VaultIdentity};
use homelab_d::DaemonContext;
use homelab_d::clock::now_unix;
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{ImageDeployer, app, call, manifest, request};

fn pinned_manifest() -> Manifest {
    let mut manifest = manifest();
    if let Some(stack) = manifest.stacks.get_mut("web_app") {
        stack.update = UpdatePolicy {
            mode: UpdateMode::PinnedDigest,
            schedule: None,
            pre_update_backup: false,
            health_timeout_secs: 10,
        };
    }
    manifest
}

fn setup(env: &TestEnv, manifest: Manifest) -> Result<(Router, TotpSeed)> {
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    let seed = TotpSeed::generate();
    hl_secrets::store_totp(layout, &identity, &seed)?;
    std::fs::write(layout.manifest_path(), manifest.to_toml_string()?)?;
    let context = DaemonContext::new(layout.clone(), manifest, Arc::new(ImageDeployer::default()))?;
    Ok((app(context), seed))
}

#[tokio::test]
async fn manual_update_rejects_missing_and_invalid_totp() -> Result<()> {
    let env = TestEnv::new()?;
    let (app, _seed) = setup(&env, pinned_manifest())?;

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/update/web_app",
            Some("test-token"),
            Some(json!({})),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["field"], "code");

    let (status, _) = call(
        &app,
        request(
            "POST",
            "/api/update/web_app",
            Some("test-token"),
            Some(json!({ "code": "  " })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = call(
        &app,
        request(
            "POST",
            "/api/update/web_app",
            Some("test-token"),
            Some(json!({ "code": "000000" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::FORBIDDEN);
    Ok(())
}

#[tokio::test]
async fn manual_update_accepts_valid_totp_and_records_sanitized_actor() -> Result<()> {
    let env = TestEnv::new()?;
    let (app, seed) = setup(&env, pinned_manifest())?;
    let code = seed.generate_code(&manifest().node.name, "admin", now_unix())?;
    let mut builder = request(
        "POST",
        "/api/update/web_app",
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
    assert_eq!(body["stack"], "web_app");
    assert_eq!(body["digest"], "sha256:next");
    assert_eq!(body["changed"], true);
    assert_eq!(body["rolled_back"], false);

    let actor = body["actor"]
        .as_str()
        .context("actor missing from response")?;
    assert_eq!(actor, format!("alice{}", "b".repeat(59)));
    assert_eq!(actor.chars().count(), 64);
    assert!(
        !actor.chars().any(|character| character.is_control()),
        "control characters must be stripped from the actor"
    );

    let audit = homelab_d::AuditLogger::for_layout(env.layout()).read_all()?;
    let event = audit
        .iter()
        .find(|event| event.kind == homelab_d::AuditKind::ImageUpdate)
        .context("image update audit event missing")?;
    assert_eq!(event.actor.as_deref(), Some(actor));
    Ok(())
}

#[tokio::test]
async fn manual_update_validates_stack_before_totp_and_rejects_bad_targets() -> Result<()> {
    let env = TestEnv::new()?;
    let (app, seed) = setup(&env, pinned_manifest())?;
    let code = seed.generate_code(&manifest().node.name, "admin", now_unix())?;

    let (status, _) = call(
        &app,
        request(
            "POST",
            "/api/update/web_app",
            None,
            Some(json!({ "code": code.clone() })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = call(
        &app,
        request(
            "POST",
            "/api/update/Bad",
            Some("test-token"),
            Some(json!({ "code": code.clone() })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = call(
        &app,
        request(
            "POST",
            "/api/update/missing",
            Some("test-token"),
            Some(json!({ "code": code.clone() })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The same code still works, proving the invalid stack name and unknown
    // target were rejected before TOTP verification consumed the code.
    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/update/web_app",
            Some("test-token"),
            Some(json!({ "code": code })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["changed"], true);
    Ok(())
}
