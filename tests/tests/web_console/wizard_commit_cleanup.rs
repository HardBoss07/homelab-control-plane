//! Web wizard commit and discard cleanup of pending session secrets.

use std::collections::BTreeMap;
use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use hl_secrets::VaultIdentity;
use hl_wizard::{WizardEvent, WizardSession, save_session};
use homelab_tests::TestEnv;
use serde_json::json;
use zeroize::Zeroizing;

use super::common::{ImageDeployer, call, context, manifest, request, web_state};

fn journal_to_totp(env: &TestEnv, id: &str) -> Result<()> {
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
    save_session(env.layout(), &session)?;
    Ok(())
}

#[tokio::test]
async fn commit_cleans_session_totp_and_admin_secrets() -> Result<()> {
    let env = TestEnv::new()?;
    std::fs::write(env.layout().manifest_path(), manifest().to_toml_string()?)?;
    hl_cli::identity::save_identity(env.layout(), &VaultIdentity::generate())?;
    super::wizard_commit::complete_add_session(&env, "commit-cleanup-01", "cleanup_app")?;
    let state = web_state(context(&env, Arc::new(ImageDeployer::default()))?);
    let app = homelab_d::web_router(state.clone());

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/wizard/resume",
            Some("test-token"),
            Some(json!({ "id": "commit-cleanup-01" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "{body}");
    state.seed_session_secrets("commit-cleanup-01").await;
    assert_eq!(state.session_secret_counts().await, (1, 1, 1));

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/wizard/commit-cleanup-01/commit",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(state.session_secret_counts().await, (0, 0, 0));
    Ok(())
}

#[tokio::test]
async fn discarded_init_session_cleans_pending_totp_seed() -> Result<()> {
    let env = TestEnv::new()?;
    journal_to_totp(&env, "totp-cleanup-01")?;
    let state = web_state(context(&env, Arc::new(ImageDeployer::default()))?);
    let app = homelab_d::web_router(state.clone());

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/wizard/resume",
            Some("test-token"),
            Some(json!({ "id": "totp-cleanup-01" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["step"], "totp-enrollment");
    assert_eq!(state.session_secret_counts().await, (1, 1, 0));
    state.seed_session_secrets("totp-cleanup-01").await;
    assert_eq!(state.session_secret_counts().await, (1, 1, 1));

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/wizard/totp-cleanup-01/commit",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_ne!(status, StatusCode::OK, "{body}");
    assert_eq!(state.session_secret_counts().await, (0, 0, 0));
    Ok(())
}
