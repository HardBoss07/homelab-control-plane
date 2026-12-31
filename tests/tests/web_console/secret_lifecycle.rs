//! F-35: vault lock discipline and accurate rotate audit copy.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use hl_secrets::{VaultData, VaultIdentity, save_vault};
use homelab_d::web_router;
use homelab_tests::TestEnv;
use serde_json::json;
use tower::ServiceExt;

use super::common::{ImageDeployer, app, call, context, request, web_state};

fn seed_vault(env: &TestEnv, vault: &VaultData) -> Result<()> {
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    Ok(save_vault(layout, &identity, vault)?)
}

#[tokio::test]
async fn secret_list_waits_for_vault_lock() -> Result<()> {
    let env = TestEnv::new()?;
    seed_vault(&env, &VaultData::new())?;
    let state = web_state(context(&env, Arc::new(ImageDeployer::default()))?);
    let router = web_router(Arc::clone(&state));
    let lock = state.vault_lock_handle();
    let guard = lock.lock_owned().await;

    let list_request = request("GET", "/api/secrets", Some("test-token"), None)?;
    let mut request_task = tokio::spawn(async move {
        match router.oneshot(list_request).await {
            Ok(response) => response.status(),
            Err(never) => match never {},
        }
    });
    let blocked = tokio::time::timeout(Duration::from_millis(50), &mut request_task).await;
    assert!(
        blocked.is_err(),
        "secret list must wait for the vault lock before reading the vault"
    );

    drop(guard);
    let status = tokio::time::timeout(Duration::from_secs(1), request_task)
        .await
        .context("secret list did not resume after lock release")??;
    assert_eq!(status, StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn rotate_audit_describes_ephemeral_env_lifecycle() -> Result<()> {
    let env = TestEnv::new()?;
    let mut vault = VaultData::new();
    vault.set_stack_secret("web_app", "STACK_TOKEN", "old-value");
    seed_vault(&env, &vault)?;
    let context = context(&env, Arc::new(ImageDeployer::default()))?;
    let audit = context.audit().clone();
    let app = app(context);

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

    let events = audit.read_all()?;
    let detail = events
        .last()
        .map(|event| event.detail.as_str())
        .context("rotate audit event missing")?;
    assert!(
        detail.contains("restart or redeploy affected stacks"),
        "rotate audit must explain how the ephemeral env is materialized"
    );
    assert!(
        !detail.contains("run apply to rematerialize .env files"),
        "rotate audit must not imply persistent .env files"
    );
    Ok(())
}
