//! WEB-08 parity: the web console generates admin secrets server-side and
//! shows them once, gates on saved confirmations, and requires a Restic
//! password with host-prep guidance. The repository validation and secret
//! hygiene tests live in admin_credentials_restic.rs. The WEB-09 access
//! email tests live in access_emails.rs. Both reuse the shared init
//! journal fixture below.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::Result;
use axum::Router;
use axum::http::StatusCode;
use hl_secrets::TotpSeed;
use hl_wizard::{TOTP_ACCOUNT, TOTP_ISSUER, WizardEvent, WizardSession, save_session};
use homelab_tests::TestEnv;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use super::common::{ImageDeployer, app, call, context, request};

const TUNNEL_CREDENTIALS: &str =
    r#"{"AccountTag":"account-tag","TunnelSecret":"tunnel-secret","TunnelID":"tunnel-123"}"#;

pub(super) fn error_message(body: &Value) -> String {
    body["error"].as_str().unwrap_or_default().to_owned()
}

/// Journals an init session through the steps before AdminCredentials,
/// including Cloudflare credentials, tunnel setup, and TOTP enrollment,
/// then saves it. The TOTP event carries a fixed seed and a code generated
/// at the same timestamp the engine will verify against.
pub(super) fn journal_to_admin(env: &TestEnv, id: &str) -> Result<()> {
    let now = homelab_d::clock::now_unix();
    let mut session = WizardSession::start_init(id, now);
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
    session.apply_event(
        WizardEvent::TunnelConfigured {
            tunnel_id: "tunnel-123".to_owned(),
            credentials_json: Zeroizing::new(TUNNEL_CREDENTIALS.to_owned()),
        },
        None,
    )?;
    let seed = vec![7_u8; 20];
    let code = TotpSeed::from_slice(&seed)?.generate_code(TOTP_ISSUER, TOTP_ACCOUNT, now)?;
    session.apply_event(
        WizardEvent::TotpEnrollment {
            seed,
            verification_code: code,
            unix_time: now,
        },
        None,
    )?;
    save_session(env.layout(), &session)?;
    Ok(())
}

pub(super) async fn resume(app: &Router, id: &str) -> Result<Value> {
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
    Ok(body)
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

/// A valid AdminCredentials payload with both confirmations set.
pub(super) fn admin_payload() -> Value {
    json!({
        "step": "admin-credentials",
        "web_api_token_saved": true,
        "webhook_secret_saved": true,
    })
}

#[tokio::test]
async fn web_admin_credentials_describe_shows_generated_secrets_once() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    journal_to_admin(&env, "admin-web-01")?;
    let resumed = resume(&app, "admin-web-01").await?;

    assert_eq!(resumed["step"], "admin-credentials");
    let token = resumed["details"]["web_api_token"]
        .as_str()
        .unwrap_or_default();
    let webhook = resumed["details"]["github_webhook_secret"]
        .as_str()
        .unwrap_or_default();
    assert_eq!(token.len(), 64, "generate_secret(32) yields 64 hex chars");
    assert_eq!(webhook.len(), 64);
    assert_ne!(token, webhook, "the two secrets must differ");
    // The event template and step output never carry the secret values.
    assert!(
        !resumed["event_template"].to_string().contains(token),
        "template leaked the generated token"
    );
    Ok(())
}

#[tokio::test]
async fn web_admin_credentials_requires_both_saved_confirmations() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    journal_to_admin(&env, "admin-web-02")?;
    resume(&app, "admin-web-02").await?;

    // No confirmations at all: the step refuses to advance.
    let (status, body) =
        submit(&app, "admin-web-02", json!({ "step": "admin-credentials" })).await?;
    assert_eq!(status, StatusCode::BAD_REQUEST.as_u16());
    let message = error_message(&body);
    assert!(
        message.contains("save both generated admin secrets"),
        "{message}"
    );

    // One confirmation is not enough; the CLI asks about each secret.
    let (status, body) = submit(
        &app,
        "admin-web-02",
        json!({
            "step": "admin-credentials",
            "web_api_token_saved": true,
        }),
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST.as_u16());
    let message = error_message(&body);
    assert!(
        message.contains("save both generated admin secrets"),
        "{message}"
    );
    Ok(())
}

#[tokio::test]
async fn web_admin_credentials_rejects_invalid_restic_repository() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    journal_to_admin(&env, "admin-web-03")?;
    resume(&app, "admin-web-03").await?;

    let mut payload = admin_payload();
    payload["restic_repository"] = json!("relative/backups");
    let (status, body) = submit(&app, "admin-web-03", payload).await?;
    assert_eq!(status, StatusCode::BAD_REQUEST.as_u16());
    let message = error_message(&body);
    assert!(message.contains("Invalid Restic repository"), "{message}");
    assert!(
        message.contains("s3:"),
        "the CLI parity message lists the accepted backends: {message}"
    );
    Ok(())
}
