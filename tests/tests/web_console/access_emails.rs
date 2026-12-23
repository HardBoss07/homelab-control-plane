//! WEB-09 parity: the access emails step validates every address and
//! fails closed on an empty list unless the operator confirms it. The
//! shared init journal fixture lives in admin_credentials.rs.

use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use homelab_tests::TestEnv;
use serde_json::json;

use super::admin_credentials::{admin_payload, error_message, journal_to_admin, resume, submit};
use super::common::{ImageDeployer, app, context};

#[tokio::test]
async fn web_access_emails_rejects_invalid_address() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    journal_to_admin(&env, "emails-web-01")?;
    resume(&app, "emails-web-01").await?;
    let (status, body) = submit(&app, "emails-web-01", admin_payload()).await?;
    assert_eq!(status, StatusCode::OK.as_u16(), "{body}");

    let (status, body) = submit(
        &app,
        "emails-web-01",
        json!({ "step": "access-emails", "emails": "not-an-email" }),
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST.as_u16());
    let message = error_message(&body);
    assert!(
        message.contains("Invalid email 'not-an-email'"),
        "{message}"
    );
    Ok(())
}

#[tokio::test]
async fn web_access_emails_empty_list_fails_closed_without_confirmation() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    journal_to_admin(&env, "emails-web-02")?;
    resume(&app, "emails-web-02").await?;
    let (status, body) = submit(&app, "emails-web-02", admin_payload()).await?;
    assert_eq!(status, StatusCode::OK.as_u16(), "{body}");

    // An empty list without the confirmation flag is rejected with the
    // fail-closed warning mirroring the CLI.
    let (status, body) = submit(
        &app,
        "emails-web-02",
        json!({ "step": "access-emails", "emails": "" }),
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST.as_u16());
    let message = error_message(&body);
    assert!(message.contains("fails closed"), "{message}");
    assert!(message.contains("control.<domain>"), "{message}");

    // The same submission with the explicit confirmation succeeds.
    let (status, body) = submit(
        &app,
        "emails-web-02",
        json!({ "step": "access-emails", "emails": "", "confirm_empty": true }),
    )
    .await?;
    assert_eq!(status, StatusCode::OK.as_u16(), "{body}");
    assert_eq!(body["complete"], true);
    Ok(())
}

#[tokio::test]
async fn web_access_emails_accepts_valid_addresses() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    journal_to_admin(&env, "emails-web-03")?;
    resume(&app, "emails-web-03").await?;
    let (status, body) = submit(&app, "emails-web-03", admin_payload()).await?;
    assert_eq!(status, StatusCode::OK.as_u16(), "{body}");

    let (status, body) = submit(
        &app,
        "emails-web-03",
        json!({ "step": "access-emails", "emails": "ops@example.com, admin@example.com" }),
    )
    .await?;
    assert_eq!(status, StatusCode::OK.as_u16(), "{body}");
    assert_eq!(body["complete"], true);
    Ok(())
}
