//! Secret rotation, actor header, bind-mount error, and pending-wizard parity.

use std::sync::Arc;

use anyhow::Result;
use axum::http::{HeaderValue, StatusCode};
use hl_secrets::{TotpSeed, VaultData, VaultIdentity};
use homelab_d::clock::now_unix;
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{ImageDeployer, app, call, context, manifest, request};

#[tokio::test]
async fn secret_rotation_validates_inputs_before_verifying_totp() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    let seed = TotpSeed::generate();
    hl_secrets::store_totp(layout, &identity, &seed)?;
    let mut vault = VaultData::new();
    vault.set_admin("NEXTCLOUD_ADMIN_PASSWORD", "old-value");
    hl_secrets::save_vault(layout, &identity, &vault)?;
    std::fs::write(layout.manifest_path(), manifest().to_toml_string()?)?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let code = seed.generate_code(&manifest().node.name, "admin", now_unix())?;

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/secrets/rotate",
            Some("test-token"),
            Some(json!({
                "scope": "admin",
                "key": "bad key!",
                "totp": code,
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["field"], "key");

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/secrets/rotate",
            Some("test-token"),
            Some(json!({
                "scope": "bogus",
                "key": "NEXTCLOUD_ADMIN_PASSWORD",
                "totp": code,
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["field"], "scope");

    // The same TOTP code still works because rejected inputs never verified it.
    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/secrets/rotate",
            Some("test-token"),
            Some(json!({
                "scope": "admin",
                "key": "NEXTCLOUD_ADMIN_PASSWORD",
                "totp": code,
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["rotated"], true);
    Ok(())
}

#[tokio::test]
async fn actor_header_strips_controls_caps_length_and_falls_back() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    hl_secrets::save_vault(layout, &identity, &VaultData::new())?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let mut first = request(
        "POST",
        "/api/secrets/set",
        Some("test-token"),
        Some(json!({
            "scope": "stack",
            "stack": "web_app",
            "key": "ACTOR_CAPPED",
            "value": "secret",
        })),
    )?;
    let raw_actor = format!("alice\t{}", "x".repeat(80));
    first
        .headers_mut()
        .insert("x-homelab-actor", HeaderValue::from_str(&raw_actor)?);
    let (status, body) = call(&app, first).await?;
    assert_eq!(status, StatusCode::OK);
    let expected = format!("alice{}", "x".repeat(59));
    assert_eq!(body["actor"], expected);
    assert_eq!(body["actor"].as_str().map(str::len), Some(64));

    let mut second = request(
        "POST",
        "/api/secrets/set",
        Some("test-token"),
        Some(json!({
            "scope": "stack",
            "stack": "web_app",
            "key": "ACTOR_FALLBACK",
            "value": "secret",
        })),
    )?;
    second
        .headers_mut()
        .insert("x-homelab-actor", HeaderValue::from_static("\t"));
    let (status, body) = call(&app, second).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["actor"], "web");
    Ok(())
}

#[tokio::test]
async fn bind_mount_rejection_maps_to_bad_request() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let stack_dir = layout.runtime_stack_dir("web_app");
    std::fs::create_dir_all(&stack_dir)?;
    let escaping = layout.data_dir().join("..").join("escape");
    std::fs::write(
        stack_dir.join("compose.yml"),
        format!(
            "services:\n  web:\n    image: nginx\n    volumes:\n      - {}:/data\n",
            escaping.display()
        ),
    )?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/stacks/web_app/start",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "validation_failed");
    assert_eq!(body["field"], "volumes");
    Ok(())
}

#[tokio::test]
async fn wizard_pending_scan_is_available() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request("GET", "/api/wizard/pending", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert!(body["pending"].as_array().is_some());
    Ok(())
}
