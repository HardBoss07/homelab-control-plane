//! WEB-07 parity: Cloudflare credential gating and the tunnel list and
//! create modes fail closed when a resumed session lost its in-memory
//! credentials. The shared journal fixture lives in tunnel_setup.rs.

use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use hl_wizard::{WizardSession, save_session};
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{ImageDeployer, app, call, context, request};
use super::tunnel_setup::{error_message, journal_init, resume, submit};

#[tokio::test]
async fn web_cloudflare_setup_requires_three_keys_not_tunnel_id() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    journal_init(&env, "cf-web-01", false)?;
    resume(&app, "cf-web-01").await?;

    // With two keys the gate names the missing CF_ZONE_ID and never asks
    // for CF_TUNNEL_ID.
    let (status, body) = submit(
        &app,
        "cf-web-01",
        json!({
            "step": "cloudflare-credentials",
            "secrets": {
                "CF_API_TOKEN": "token",
                "CF_ACCOUNT_ID": "account",
            },
        }),
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST.as_u16());
    let message = error_message(&body);
    assert!(
        message.contains("missing Cloudflare value CF_ZONE_ID"),
        "{message}"
    );
    assert!(
        !message.contains("CF_TUNNEL_ID"),
        "tunnel key leaked: {message}"
    );

    // All three keys pass the local gate and reach zone verification. An
    // embedded control character fails HTTP header validation inside the
    // client before any network call, so the check fails deterministically
    // offline. The failure must be a Cloudflare check error, never a
    // missing CF_TUNNEL_ID complaint.
    let (status, body) = submit(
        &app,
        "cf-web-01",
        json!({
            "step": "cloudflare-credentials",
            "secrets": {
                "CF_API_TOKEN": "token\u{1}value",
                "CF_ACCOUNT_ID": "account",
                "CF_ZONE_ID": "zone",
            },
        }),
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST.as_u16());
    let message = error_message(&body);
    assert!(
        message.contains("Cloudflare check failed"),
        "the three-key gate passed but verification did not fail: {message}"
    );
    assert!(
        !message.contains("CF_TUNNEL_ID"),
        "tunnel key leaked: {message}"
    );
    Ok(())
}

#[tokio::test]
async fn web_tunnel_list_and_create_require_session_credentials() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    // Unknown sessions get a not-found response.
    let (status, _) = call(
        &app,
        request(
            "GET",
            "/api/wizard/missing-session/tunnels",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Resumed sessions keep non-secret node data but lose in-memory
    // Cloudflare credentials, so listing tunnels and create mode both fail
    // closed with a clear credential error instead of a network call.
    journal_init(&env, "tunnel-web-02", true)?;
    resume(&app, "tunnel-web-02").await?;

    let (status, body) = call(
        &app,
        request(
            "GET",
            "/api/wizard/tunnel-web-02/tunnels",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let message = error_message(&body);
    assert!(
        message.contains("missing Cloudflare credential CF_API_TOKEN"),
        "{message}"
    );

    let (status, body) = submit(
        &app,
        "tunnel-web-02",
        json!({
            "step": "tunnel-setup",
            "mode": "create",
            "tunnel_name": "node-web-tunnel",
        }),
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST.as_u16());
    let message = error_message(&body);
    assert!(
        message.contains("missing Cloudflare credential CF_API_TOKEN"),
        "{message}"
    );
    Ok(())
}

#[tokio::test]
async fn web_cloudflare_verification_requires_active_matching_session() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let payload = json!({
        "step": "cloudflare-credentials",
        "secrets": {
            "CF_API_TOKEN": "token\u{1}value",
            "CF_ACCOUNT_ID": "account",
            "CF_ZONE_ID": "zone",
        },
    });

    // Missing session fails before any Cloudflare verification.
    let (status, body) = submit(&app, "missing-session", payload.clone()).await?;
    assert_eq!(status, StatusCode::NOT_FOUND.as_u16());
    assert!(
        !error_message(&body).contains("Cloudflare check failed"),
        "missing session triggered Cloudflare verification: {body}"
    );

    // Wrong flow fails before Cloudflare verification.
    journal_init(&env, "cf-add-flow", false)?;
    resume(&app, "cf-add-flow").await?;
    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/wizard/add/step",
            Some("test-token"),
            Some(json!({
                "session_id": "cf-add-flow",
                "step": "cloudflare-credentials",
                "secrets": {
                    "CF_API_TOKEN": "token\u{1}value",
                    "CF_ACCOUNT_ID": "account",
                    "CF_ZONE_ID": "zone",
                },
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        !body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("Cloudflare check failed"),
        "wrong-flow session triggered Cloudflare verification: {body}"
    );

    // A matching init session at the wrong step fails before verification.
    let early = WizardSession::start_init("cf-early-step", homelab_d::clock::now_unix());
    save_session(env.layout(), &early)?;
    resume(&app, "cf-early-step").await?;
    let (status, body) = submit(&app, "cf-early-step", payload).await?;
    assert_eq!(status, StatusCode::BAD_REQUEST.as_u16());
    assert!(
        error_message(&body).contains("not awaiting Cloudflare credentials"),
        "{body}"
    );
    Ok(())
}
