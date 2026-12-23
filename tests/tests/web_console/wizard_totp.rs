//! WEB-06 parity: the TOTP enrollment step never serializes the raw seed
//! bytes. The API response carries only the otpauth URI, the QR ASCII
//! block, and an empty verification code template.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use hl_wizard::{WizardEvent, WizardSession, WizardStep, save_session};
use homelab_tests::TestEnv;
use serde_json::json;
use zeroize::Zeroizing;

use super::common::{ImageDeployer, app, call, context, request};

#[tokio::test]
async fn totp_enrollment_api_never_returns_seed_bytes() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    // Journal an init session that already passed every step before TOTP
    // enrollment. Resuming it through the console exercises the real describe
    // path without live Cloudflare credentials or external network access.
    let mut session = WizardSession::start_init("totp-web-01", homelab_d::clock::now_unix());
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
            tunnel_id: "tunnel-web".to_owned(),
            credentials_json: Zeroizing::new(
                r#"{"AccountTag":"account","TunnelSecret":"secret","TunnelID":"tunnel-web"}"#
                    .to_owned(),
            ),
        },
        None,
    )?;
    assert_eq!(session.current_step(), Some(WizardStep::TotpEnrollment));
    save_session(env.layout(), &session)?;

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/wizard/resume",
            Some("test-token"),
            Some(json!({ "id": "totp-web-01" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["step"], "totp-enrollment");

    // The step template asks only for the verification code. The seed stays
    // server-side in the pending seed store and is never serialized.
    let template = &body["event_template"]["TotpEnrollment"];
    assert!(
        template.get("seed").is_none(),
        "event template must not expose seed bytes: {template}"
    );
    assert_eq!(template["verification_code"].as_str(), Some(""));

    // The sanitized enrollment details carry the otpauth URI and QR text.
    let uri = body["details"]["otpauth_uri"]
        .as_str()
        .context("otpauth URI missing from enrollment details")?;
    assert!(uri.starts_with("otpauth://totp/"), "unexpected uri: {uri}");
    assert!(
        body["details"]["qr_ascii"]
            .as_str()
            .is_some_and(|qr| !qr.is_empty()),
        "QR ASCII block missing from enrollment details"
    );

    // No key named seed may appear anywhere in the response payload.
    assert!(
        !body.to_string().contains("\"seed\""),
        "response leaked a seed field: {}",
        body
    );
    Ok(())
}
