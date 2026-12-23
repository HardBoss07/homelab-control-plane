//! WEB-08 parity: Restic repository validation for the admin credentials
//! step and the guarantee that generated secrets never leak into the
//! response or the transaction journal. The shared init journal fixture
//! lives in admin_credentials.rs.

use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use homelab_tests::TestEnv;
use serde_json::json;

use super::admin_credentials::{admin_payload, error_message, journal_to_admin, resume, submit};
use super::common::{ImageDeployer, app, context};

#[tokio::test]
async fn web_admin_credentials_local_repository_requires_password_with_host_prep() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    journal_to_admin(&env, "admin-web-04")?;
    resume(&app, "admin-web-04").await?;

    // A local repository without a password lists the exact host commands,
    // because the unprivileged daemon cannot prepare the directory itself.
    let mut payload = admin_payload();
    payload["restic_repository"] = json!("/srv/backups/restic");
    let (status, body) = submit(&app, "admin-web-04", payload).await?;
    assert_eq!(status, StatusCode::BAD_REQUEST.as_u16());
    let message = error_message(&body);
    assert!(
        message.contains("install -d -m 0700 '/srv/backups/restic'"),
        "{message}"
    );
    assert!(
        message.contains("chown homelab:homelab '/srv/backups/restic'"),
        "{message}"
    );
    assert!(
        message.contains("/etc/systemd/system/homelab-d.service.d/restic-path.conf"),
        "outside the managed root the drop-in guidance is required: {message}"
    );

    // With the password the same payload advances to AccessEmails.
    let mut payload = admin_payload();
    payload["restic_repository"] = json!("/srv/backups/restic");
    payload["restic_password"] = json!("repository-passphrase");
    let (status, body) = submit(&app, "admin-web-04", payload).await?;
    assert_eq!(status, StatusCode::OK.as_u16(), "{body}");
    assert_eq!(body["step"], "access-emails");
    Ok(())
}

#[tokio::test]
async fn web_admin_credentials_normalizes_repository_paths_for_dropin_scope() -> Result<()> {
    let env = TestEnv::new()?;
    let root = env.layout().root();
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    journal_to_admin(&env, "admin-web-06")?;
    resume(&app, "admin-web-06").await?;

    let mut payload = admin_payload();
    payload["restic_repository"] = json!(format!("{}/../outside-repo", root.display()));
    let (status, body) = submit(&app, "admin-web-06", payload).await?;
    assert_eq!(status, StatusCode::BAD_REQUEST.as_u16());
    let message = error_message(&body);
    assert!(message.contains("is outside"), "{message}");
    assert!(message.contains("restic-path.conf"), "{message}");

    let mut payload = admin_payload();
    payload["restic_repository"] = json!(format!("{}/nested/../inside-repo", root.display()));
    let (status, body) = submit(&app, "admin-web-06", payload).await?;
    assert_eq!(status, StatusCode::BAD_REQUEST.as_u16());
    let message = error_message(&body);
    assert!(
        !message.contains("restic-path.conf"),
        "a path inside the managed root must not require the drop-in: {message}"
    );
    Ok(())
}

#[tokio::test]
async fn web_admin_credentials_secrets_stay_out_of_response_and_journal() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    journal_to_admin(&env, "admin-web-05")?;
    let resumed = resume(&app, "admin-web-05").await?;
    let token = resumed["details"]["web_api_token"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    let webhook = resumed["details"]["github_webhook_secret"]
        .as_str()
        .unwrap_or_default()
        .to_owned();

    let mut payload = admin_payload();
    payload["restic_repository"] = json!("/srv/backups/restic");
    payload["restic_password"] = json!("repository-passphrase");
    let (status, body) = submit(&app, "admin-web-05", payload).await?;
    assert_eq!(status, StatusCode::OK.as_u16(), "{body}");
    let rendered = body.to_string();
    assert!(
        !rendered.contains(&token),
        "response leaked the generated token"
    );
    assert!(
        !rendered.contains(&webhook),
        "response leaked the generated webhook secret"
    );
    assert!(
        !rendered.contains("repository-passphrase"),
        "response leaked the restic password"
    );

    // The journal records the session after every transition; the secret
    // fields are serde-skipped, so no vault value reaches the transaction.
    let journal = env
        .layout()
        .transactions_dir()
        .join("init-node-admin-web-05.wizard.tmp");
    let contents = std::fs::read_to_string(&journal)?;
    assert!(
        !contents.contains(&token),
        "journal leaked the generated token"
    );
    assert!(
        !contents.contains(&webhook),
        "journal leaked the generated webhook secret"
    );
    assert!(
        !contents.contains("repository-passphrase"),
        "journal leaked the restic password"
    );
    Ok(())
}
