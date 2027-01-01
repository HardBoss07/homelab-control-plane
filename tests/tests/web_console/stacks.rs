//! Stack removal endpoint gates: TOTP confirmation and compose-failure safety.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use hl_secrets::{TotpSeed, VaultIdentity};
use homelab_d::clock::now_unix;
use homelab_d::{AuditKind, AuditLogger};
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{ImageDeployer, app, call, context, manifest, request};

/// Builds a host identity, stores a synthetic TOTP seed, and writes the
/// fixture manifest to disk. Returns the seed so tests can derive codes.
fn setup(env: &TestEnv) -> Result<TotpSeed> {
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    let seed = TotpSeed::generate();
    hl_secrets::store_totp(layout, &identity, &seed)?;
    std::fs::write(layout.manifest_path(), manifest().to_toml_string()?)?;
    Ok(seed)
}

/// Derives the code valid for the current time window under the fixture
/// manifest's issuer, matching the daemon's verification parameters.
fn current_code(seed: &TotpSeed) -> Result<String> {
    Ok(seed.generate_code(&manifest().node.name, "admin", now_unix())?)
}

fn assert_no_removal_audit(layout: &hl_core::PathLayout) -> Result<()> {
    let events = AuditLogger::for_layout(layout).read_all()?;
    assert!(
        events
            .iter()
            .all(|event| event.kind != AuditKind::StackRemoved),
        "a removal that never completed must not leave an audit event"
    );
    Ok(())
}

#[tokio::test]
async fn stack_removal_requires_a_valid_totp_code() -> Result<()> {
    let env = TestEnv::new()?;
    let _seed = setup(&env)?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let before = std::fs::read(env.layout().manifest_path())?;

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/stacks/web_app/remove",
            Some("test-token"),
            Some(json!({ "code": "000000", "confirm": "web_app" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], "forbidden");

    let after = std::fs::read(env.layout().manifest_path())?;
    assert_eq!(
        before, after,
        "a rejected removal must not rewrite the manifest"
    );
    assert_no_removal_audit(env.layout())?;
    Ok(())
}

#[tokio::test]
async fn stack_removal_compose_failure_keeps_manifest_and_cleans_env() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let seed = setup(&env)?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    // The compose spawn needs the runtime workdir to exist. A legacy env file
    // must also be removed by the guard after the failed compose down.
    std::fs::create_dir_all(layout.runtime_stack_dir("web_app"))?;
    let env_file = layout.stack_env_file("web_app");
    let parent = env_file
        .parent()
        .context("env file path has no parent directory")?;
    std::fs::create_dir_all(parent)?;
    std::fs::write(&env_file, "SYNTHETIC_KEY=dummy-value\n")?;

    let before = std::fs::read(layout.manifest_path())?;

    // No Compose file exists in the test tree, so `compose down` fails on
    // every host whether or not a docker daemon is present.
    let (status, _) = call(
        &app,
        request(
            "POST",
            "/api/stacks/web_app/remove",
            Some("test-token"),
            Some(json!({ "code": current_code(&seed)?, "confirm": "web_app" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);

    let after = std::fs::read(layout.manifest_path())?;
    assert_eq!(
        before, after,
        "a failed compose down must never rewrite the manifest from a stale snapshot"
    );
    assert!(
        !env_file.exists(),
        "a failed removal must still clean the legacy env file"
    );
    assert!(
        !layout.stack_env_dir("web_app").exists(),
        "a failed removal must still clean the scoped env directory"
    );
    assert_no_removal_audit(layout)?;
    Ok(())
}

#[tokio::test]
async fn stack_removal_validation_failure_aborts_before_compose_down() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let seed = setup(&env)?;
    let mut invalid = manifest();
    invalid.node.domain = "bad_domain".to_owned();
    std::fs::remove_file(layout.manifest_path())?;
    let daemon_context =
        homelab_d::DaemonContext::new(layout.clone(), invalid, Arc::new(ImageDeployer::default()))?;
    let app = app(daemon_context);

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/stacks/web_app/remove",
            Some("test-token"),
            Some(json!({ "code": current_code(&seed)?, "confirm": "web_app" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["code"], "validation_failed");
    assert_no_removal_audit(layout)?;
    Ok(())
}
