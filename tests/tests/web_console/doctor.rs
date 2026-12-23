//! Doctor endpoint checks for symlinked identity and secrets paths.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use hl_secrets::VaultIdentity;
use homelab_tests::TestEnv;
use serde_json::Value;

use super::common::{ImageDeployer, app, call, context, request};

/// Finds the named check in a doctor response body.
fn named_check<'a>(body: &'a Value, name: &str) -> Result<&'a Value> {
    let checks = body["checks"].as_array().context("checks array missing")?;
    checks
        .iter()
        .find(|check| check["name"] == name)
        .with_context(|| format!("check '{name}' missing from doctor report"))
}

/// Asserts a check failed and named the symlink substitution in its detail.
fn assert_symlink_failure(check: &Value, expected_name: &str) -> Result<()> {
    assert_eq!(check["name"], expected_name);
    assert_eq!(
        check["status"], "fail",
        "a symlinked path must never pass the doctor check"
    );
    assert!(
        check["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("symlink")),
        "the detail must name the symlink substitution"
    );
    Ok(())
}

#[tokio::test]
async fn doctor_rejects_symlinked_identity_file() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    // Store the real key outside the secrets directory, then link it in.
    let outside = layout.root().join("outside-identity.key");
    std::fs::write(&outside, identity.secret_key().as_str())?;
    let identity_path = layout.secrets_dir().join("identity.key");
    std::os::unix::fs::symlink(&outside, &identity_path)?;

    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, body) = call(
        &app,
        request("GET", "/api/doctor", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_symlink_failure(named_check(&body, "identity key")?, "identity key")
}

#[tokio::test]
async fn doctor_rejects_non_regular_identity_path() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity_path = layout.secrets_dir().join("identity.key");
    std::fs::create_dir_all(&identity_path)?;

    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, body) = call(
        &app,
        request("GET", "/api/doctor", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let check = named_check(&body, "identity key")?;
    assert_eq!(check["status"], "fail");
    assert!(
        check["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("not a regular file")),
        "non-regular identity path must be reported clearly: {check}"
    );
    Ok(())
}

#[tokio::test]
async fn doctor_rejects_symlinked_secrets_dir() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    // Replace the real secrets directory with a symlink to a directory elsewhere.
    let outside = layout.root().join("outside-secrets");
    std::fs::rename(layout.secrets_dir(), &outside)?;
    std::os::unix::fs::symlink(&outside, layout.secrets_dir())?;

    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, body) = call(
        &app,
        request("GET", "/api/doctor", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_symlink_failure(named_check(&body, "root layout")?, "root layout")
}
