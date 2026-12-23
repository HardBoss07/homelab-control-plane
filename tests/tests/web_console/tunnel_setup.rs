//! WEB-07 parity: the Cloudflare gate needs only three keys, and tunnel
//! setup supports create, reuse, and manual modes like hl-cli. The
//! credential gating tests live in tunnel_setup_cloudflare.rs and reuse
//! the shared journal fixture below.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::Result;
use axum::Router;
use axum::http::StatusCode;
use hl_wizard::{WizardEvent, WizardSession, save_session};
use homelab_tests::TestEnv;
use serde_json::{Value, json};

use super::common::{ImageDeployer, app, call, context, request};

const TUNNEL_CREDENTIALS: &str =
    r#"{"AccountTag":"account-tag","TunnelSecret":"tunnel-secret","TunnelID":"tunnel-123"}"#;

pub(super) fn error_message(body: &Value) -> String {
    body["error"].as_str().unwrap_or_default().to_owned()
}

/// Journals an init session through the steps before Cloudflare setup,
/// optionally including CloudflareCredentials, then saves it. Resume
/// re-inserts the engine with the journal created_at as the idle stamp, so
/// the fixture uses the current time or the session expires immediately.
pub(super) fn journal_init(env: &TestEnv, id: &str, with_cloudflare: bool) -> Result<()> {
    let mut session = WizardSession::start_init(id, homelab_d::clock::now_unix());
    session.apply_event(
        WizardEvent::HostPrerequisitesVerified { verified: true },
        None,
    )?;
    session.apply_event(WizardEvent::MasterKeyConfirmed { confirmed: true }, None)?;
    session.apply_event(
        WizardEvent::NodeIdentity {
            name: "node-web".to_owned(),
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::RootDomain {
            domain: "example.com".to_owned(),
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::TailscaleIp {
            ip: "100.64.0.10".to_owned(),
        },
        None,
    )?;
    if with_cloudflare {
        session.apply_event(
            WizardEvent::CloudflareCredentials {
                secrets: BTreeMap::from([
                    ("CF_API_TOKEN".to_owned(), "token".to_owned()),
                    ("CF_ACCOUNT_ID".to_owned(), "account".to_owned()),
                    ("CF_ZONE_ID".to_owned(), "zone".to_owned()),
                ]),
                verified: true,
            },
            None,
        )?;
    }
    save_session(env.layout(), &session)?;
    Ok(())
}

pub(super) async fn resume(app: &Router, id: &str) -> Result<()> {
    let (status, body) = call(
        app,
        request(
            "POST",
            "/api/wizard/resume",
            Some("test-token"),
            Some(json!({ "id": id })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "resume failed: {body}");
    Ok(())
}

/// Posts one typed init step and returns the status plus response body.
pub(super) async fn submit(app: &Router, session_id: &str, payload: Value) -> Result<(u16, Value)> {
    let mut body = payload;
    body["session_id"] = json!(session_id);
    let (status, value) = call(
        app,
        request(
            "POST",
            "/api/wizard/init/step",
            Some("test-token"),
            Some(body),
        )?,
    )
    .await?;
    Ok((status.as_u16(), value))
}

#[tokio::test]
async fn web_tunnel_setup_manual_validates_id_and_credentials() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    journal_init(&env, "tunnel-web-01", true)?;
    resume(&app, "tunnel-web-01").await?;

    // An empty tunnel id fails before the event is emitted.
    let (status, body) = submit(
        &app,
        "tunnel-web-01",
        json!({
            "step": "tunnel-setup",
            "mode": "manual",
            "tunnel_id": "",
            "credentials_json": TUNNEL_CREDENTIALS,
        }),
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST.as_u16());
    let message = error_message(&body);
    assert!(
        message.contains("Cloudflare Tunnel ID is required"),
        "{message}"
    );

    // Credentials missing TunnelSecret are rejected with the CLI message.
    let (status, body) = submit(
        &app,
        "tunnel-web-01",
        json!({
            "step": "tunnel-setup",
            "mode": "manual",
            "tunnel_id": "tunnel-123",
            "credentials_json": r#"{"AccountTag":"account-tag","TunnelID":"tunnel-123"}"#,
        }),
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST.as_u16());
    let message = error_message(&body);
    assert!(
        message.contains("tunnel credentials are missing TunnelSecret"),
        "{message}"
    );

    // A complete manual submission advances to TOTP enrollment.
    let (status, body) = submit(
        &app,
        "tunnel-web-01",
        json!({
            "step": "tunnel-setup",
            "mode": "manual",
            "tunnel_id": "tunnel-123",
            "credentials_json": TUNNEL_CREDENTIALS,
        }),
    )
    .await?;
    assert_eq!(status, StatusCode::OK.as_u16());
    assert_eq!(body["step"], "totp-enrollment");
    Ok(())
}
