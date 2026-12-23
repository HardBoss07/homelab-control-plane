//! Scope-aware TOTP gating for the web secret set and rotate endpoints.
//!
//! WEB-01 and WEB-02: admin scope mutations require a fresh TOTP code while
//! stack scope mutations skip the second factor, matching the hl-cli secret
//! commands. Rotated values use the 64-character hex generator.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::Router;
use axum::http::StatusCode;
use hl_secrets::{TotpSeed, VaultData, VaultIdentity, load_vault, save_vault};
use homelab_d::clock::now_unix;
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{ImageDeployer, app, call, context, manifest, request};

/// Saves the identity, stores a TOTP seed, persists the vault, and builds the
/// console router for one isolated test environment.
fn console(
    env: &TestEnv,
    identity: &VaultIdentity,
    seed: &TotpSeed,
    vault: &VaultData,
) -> Result<Router> {
    let layout = env.layout();
    hl_cli::identity::save_identity(layout, identity)?;
    hl_secrets::store_totp(layout, identity, seed)?;
    save_vault(layout, identity, vault)?;
    Ok(app(context(env, Arc::new(ImageDeployer::default()))?))
}

/// Returns true when the value is exactly 64 lowercase or uppercase hex chars.
fn is_hex_64(value: &str) -> bool {
    value.len() == 64 && value.chars().all(|character| character.is_ascii_hexdigit())
}

#[tokio::test]
async fn admin_set_requires_totp() -> Result<()> {
    let env = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    let seed = TotpSeed::generate();
    let app = console(&env, &identity, &seed, &VaultData::new())?;

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/secrets/set",
            Some("test-token"),
            Some(json!({
                "scope": "admin",
                "key": "ADMIN_TOKEN",
                "value": "a-value",
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["field"], "totp");
    Ok(())
}

#[tokio::test]
async fn admin_set_succeeds_with_totp() -> Result<()> {
    let env = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    let seed = TotpSeed::generate();
    let app = console(&env, &identity, &seed, &VaultData::new())?;
    let code = seed.generate_code(&manifest().node.name, "admin", now_unix())?;

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/secrets/set",
            Some("test-token"),
            Some(json!({
                "scope": "admin",
                "key": "ADMIN_TOKEN",
                "value": "a-value",
                "totp": code,
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["stored"], true);
    assert_eq!(body["scope"], "admin");
    Ok(())
}

#[tokio::test]
async fn stack_set_skips_totp() -> Result<()> {
    let env = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    let seed = TotpSeed::generate();
    let app = console(&env, &identity, &seed, &VaultData::new())?;

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/secrets/set",
            Some("test-token"),
            Some(json!({
                "scope": "stack",
                "stack": "web_app",
                "key": "STACK_TOKEN",
                "value": "a-value",
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["stored"], true);
    assert_eq!(body["scope"], "stack");
    Ok(())
}

#[tokio::test]
async fn stack_rotate_skips_totp() -> Result<()> {
    let env = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    let seed = TotpSeed::generate();
    let mut vault = VaultData::new();
    vault.set_stack_secret("web_app", "STACK_TOKEN", "old-value");
    let app = console(&env, &identity, &seed, &vault)?;

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/secrets/rotate",
            Some("test-token"),
            Some(json!({
                "scope": "stack",
                "stack": "web_app",
                "key": "STACK_TOKEN",
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["rotated"], true);
    assert_eq!(body["scope"], "stack");
    Ok(())
}

#[tokio::test]
async fn admin_rotate_requires_totp() -> Result<()> {
    let env = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    let seed = TotpSeed::generate();
    let mut vault = VaultData::new();
    vault.set_admin("ADMIN_TOKEN", "old-value");
    let app = console(&env, &identity, &seed, &vault)?;

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/secrets/rotate",
            Some("test-token"),
            Some(json!({
                "scope": "admin",
                "key": "ADMIN_TOKEN",
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["field"], "totp");
    Ok(())
}

#[tokio::test]
async fn rotate_generates_64_hex() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    let seed = TotpSeed::generate();
    let mut vault = VaultData::new();
    vault.set_admin("ADMIN_TOKEN", "old-value");
    let app = console(&env, &identity, &seed, &vault)?;
    let code = seed.generate_code(&manifest().node.name, "admin", now_unix())?;

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/secrets/rotate",
            Some("test-token"),
            Some(json!({
                "scope": "admin",
                "key": "ADMIN_TOKEN",
                "totp": code,
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["rotated"], true);

    let stored = load_vault(layout, &identity)?;
    let value = stored
        .admin_value("ADMIN_TOKEN")
        .context("rotated admin value missing")?;
    assert!(
        is_hex_64(value),
        "rotated value must be 64 hex chars from generate_secret(32)"
    );
    Ok(())
}
