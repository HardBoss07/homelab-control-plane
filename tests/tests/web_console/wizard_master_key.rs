//! WEB-05 parity: the master key backup step delivers the age secret key
//! and public recipient once and requires two independent confirmation
//! gates before it advances.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use hl_secrets::VaultIdentity;
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{ImageDeployer, app, call, context, request};

#[tokio::test]
async fn master_key_backup_requires_both_confirmation_gates() -> Result<()> {
    let env = TestEnv::new()?;
    hl_cli::identity::save_identity(env.layout(), &VaultIdentity::generate())?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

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
    let id = started["session_id"]
        .as_str()
        .context("session id missing")?;

    let (status, _) = call(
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

    // Only the secret key gate confirmed: the step must not advance.
    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/wizard/init/step",
            Some("test-token"),
            Some(json!({
                "session_id": id,
                "step": "master-key-backup",
                "secret_saved": true,
                "recipient_saved": false
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body["error"].as_str().is_some(),
        "rejection must carry an error message: {body}"
    );

    // Only the recipient gate confirmed: still rejected.
    let (status, _) = call(
        &app,
        request(
            "POST",
            "/api/wizard/init/step",
            Some("test-token"),
            Some(json!({
                "session_id": id,
                "step": "master-key-backup",
                "secret_saved": false,
                "recipient_saved": true
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Neither gate confirmed: still rejected.
    let (status, _) = call(
        &app,
        request(
            "POST",
            "/api/wizard/init/step",
            Some("test-token"),
            Some(json!({
                "session_id": id,
                "step": "master-key-backup"
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Both gates confirmed: the step advances to node identity.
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
    Ok(())
}

#[tokio::test]
async fn master_key_backup_details_never_persist_the_secret_key() -> Result<()> {
    let env = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(env.layout(), &identity)?;
    let secret_key = identity.secret_key().to_string();
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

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
    let id = started["session_id"]
        .as_str()
        .context("session id missing")?;

    // Advancing host prerequisites describes the master-key-backup step and
    // delivers the backup material once, like hl-cli does.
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

    let details = &advanced["details"];
    assert_eq!(
        details["secret_key"].as_str(),
        Some(secret_key.as_str()),
        "the step must deliver the master secret key once"
    );
    assert_eq!(
        details["recipient_string"].as_str(),
        Some(identity.recipient_string().as_str()),
        "the step must deliver the public recipient"
    );
    assert!(
        details["qr_ascii"]
            .as_str()
            .is_some_and(|qr| !qr.is_empty()),
        "the step must deliver the secret key QR ASCII block"
    );
    assert!(
        details["recipient_qr_ascii"]
            .as_str()
            .is_some_and(|qr| !qr.is_empty()),
        "the step must deliver the recipient QR ASCII block"
    );

    // The event template asks for two separate confirmations.
    let template = &advanced["event_template"]["MasterKeyConfirmed"];
    assert_eq!(template["secret_saved"].as_bool(), Some(false));
    assert_eq!(template["recipient_saved"].as_bool(), Some(false));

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

    // The secret key must never be written into any wizard transaction
    // journal on disk, even though the response delivered it once.
    let mut journaled = 0;
    for entry in std::fs::read_dir(env.layout().transactions_dir())? {
        let path = entry?.path();
        let bytes = std::fs::read(&path)?;
        let text = String::from_utf8_lossy(&bytes);
        assert!(
            !text.contains(&secret_key),
            "secret key leaked into transaction journal {}",
            path.display()
        );
        journaled += 1;
    }
    assert!(
        journaled > 0,
        "an active wizard session must be journaled for crash recovery"
    );
    Ok(())
}
