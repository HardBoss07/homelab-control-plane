//! Console wizard session lifecycle: host identity gate, bearer auth,
//! step journaling, and resume conflict behavior. The master key backup
//! and TOTP enrollment tests live in wizard_master_key.rs and
//! wizard_totp.rs.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use hl_secrets::VaultIdentity;
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{ImageDeployer, app, call, context, request};

#[tokio::test]
async fn web_init_requires_host_identity() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/wizard",
            Some("test-token"),
            Some(json!({ "flow": "init" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let message = body["error"].as_str().unwrap_or_default();
    assert!(
        message.contains("sudo hl-cli init"),
        "error must name the host command: {message}"
    );
    assert!(hl_wizard::list_pending_transactions(env.layout())?.is_empty());
    Ok(())
}

#[tokio::test]
async fn wizard_requires_bearer_and_journals_each_step() -> Result<()> {
    let env = TestEnv::new()?;
    hl_cli::identity::save_identity(env.layout(), &VaultIdentity::generate())?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, _) = call(&app, request("GET", "/api/wizard/missing", None, None)?).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, started) = call(
        &app,
        request(
            "POST",
            "/api/wizard",
            Some("test-token"),
            Some(json!({ "flow": "init" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(started["step"], "host-prerequisites");
    let id = started["session_id"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("session id missing"))?;

    let (status, advanced) = call(
        &app,
        request(
            "POST",
            "/api/wizard/init/step",
            Some("test-token"),
            Some(json!({
                "session_id": id,
                "step": "host-prerequisites",
                "verified": true
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(advanced["step"], "master-key-backup");

    let (status, advanced) = call(
        &app,
        request(
            "POST",
            "/api/wizard/init/step",
            Some("test-token"),
            Some(json!({
                "session_id": id,
                "step": "master-key-backup",
                "secret_saved": true,
                "recipient_saved": true
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(advanced["step"], "node-identity");

    let (status, advanced) = call(
        &app,
        request(
            "POST",
            "/api/wizard/init/step",
            Some("test-token"),
            Some(json!({
                "session_id": id,
                "step": "node-identity",
                "name": "node"
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(advanced["step"], "root-domain");

    let (status, _) = call(
        &app,
        request(
            "POST",
            "/api/wizard/init/step",
            Some("test-token"),
            Some(json!({
                "session_id": id,
                "step": "root-domain"
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let (status, aborted) = call(
        &app,
        request(
            "POST",
            &format!("/api/wizard/{id}/abort"),
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(aborted["discarded"], true);
    assert!(hl_wizard::list_pending_transactions(env.layout())?.is_empty());
    Ok(())
}

#[tokio::test]
async fn resume_active_session_conflicts_before_any_journal_scan() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, started) = call(
        &app,
        request(
            "POST",
            "/api/wizard",
            Some("test-token"),
            Some(json!({ "flow": "add" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let id = started["session_id"]
        .as_str()
        .context("session id missing")?;
    assert!(
        !hl_wizard::list_pending_transactions(env.layout())?.is_empty(),
        "a started session must be journaled for crash recovery"
    );

    // Remove the journal so the transaction is no longer pending on disk.
    // Resuming the live session must still conflict, which only holds when
    // the in-memory check short-circuits before the journal scan and engine
    // load, so a rejected resume cannot mint a pending TOTP seed.
    for entry in std::fs::read_dir(env.layout().transactions_dir())? {
        std::fs::remove_file(entry?.path())?;
    }

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/wizard/resume",
            Some("test-token"),
            Some(json!({ "id": id })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "wizard_session_active");
    Ok(())
}
