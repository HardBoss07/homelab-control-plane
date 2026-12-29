//! Lifecycle journal events: auth, apply, and secret metadata only.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use hl_secrets::{VaultData, VaultIdentity};
use homelab_d::{AuditKind, AuditLogger};
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{ImageDeployer, app, call, context, manifest, request};

#[tokio::test]
async fn auth_and_apply_lifecycle_events_are_journaled_without_secrets() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, _) = call(
        &app,
        request("POST", "/api/auth/login", Some("wrong-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let (status, _) = call(
        &app,
        request("POST", "/api/auth/login", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = call(&app, request("POST", "/api/auth/logout", None, None)?).await?;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/apply",
            Some("test-token"),
            Some(json!({ "stack": "web_app" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::ACCEPTED, "apply response: {body}");
    let events_url = body["events_url"]
        .as_str()
        .context("events_url missing from apply response")?;
    let (events_status, _) =
        call(&app, request("GET", events_url, Some("test-token"), None)?).await?;
    assert_eq!(events_status, StatusCode::OK);

    let (status, body) = call(
        &app,
        request("GET", "/api/journal?kind=auth", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let auth_events = body["events"]
        .as_array()
        .context("auth events missing from journal")?;
    assert_eq!(auth_events.len(), 2);
    let details: Vec<&str> = auth_events
        .iter()
        .filter_map(|event| event["detail"].as_str())
        .collect();
    assert!(
        !details.iter().any(|detail| detail.contains("login failed")),
        "invalid login attempts must stay in tracing, not the audit journal"
    );
    assert!(
        details
            .iter()
            .any(|detail| detail.contains("login succeeded"))
    );
    assert!(details.iter().any(|detail| detail.contains("logout")));

    let (status, body) = call(
        &app,
        request("GET", "/api/journal?kind=apply", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let apply_events = body["events"]
        .as_array()
        .context("apply events missing from journal")?;
    assert_eq!(apply_events.len(), 2);
    assert_eq!(
        apply_events[0]["detail"],
        "apply started for stack(s): web_app"
    );
    assert_eq!(
        apply_events[1]["detail"],
        "apply completed for stack(s): web_app"
    );

    let (status, body) = call(
        &app,
        request("GET", "/api/journal?level=error", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !body["events"].as_array().is_some_and(|events| {
            events.iter().any(|event| {
                event["kind"] == "auth"
                    && event["detail"]
                        .as_str()
                        .is_some_and(|detail| detail.contains("login failed"))
            })
        }),
        "failed login attempts must not be persisted as audit events: {body}"
    );

    let raw = std::fs::read_to_string(env.layout().journal_path())?;
    assert!(!raw.contains("wrong-token"), "journal leaked attempt value");
    assert!(
        !raw.contains("test-token"),
        "journal leaked configured token"
    );
    let reloaded = AuditLogger::for_layout(env.layout()).read_all()?;
    assert!(reloaded.iter().any(|event| event.kind == AuditKind::Auth));
    assert!(reloaded.iter().any(|event| event.kind == AuditKind::Apply));
    Ok(())
}

#[tokio::test]
async fn secret_set_and_rotate_journal_key_metadata_without_values() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    hl_secrets::save_vault(layout, &identity, &VaultData::new())?;
    std::fs::write(layout.manifest_path(), manifest().to_toml_string()?)?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let secret_value = "do-not-log-this-value";
    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/secrets/set",
            Some("test-token"),
            Some(json!({
                "scope": "stack",
                "stack": "web_app",
                "key": "API_KEY",
                "value": secret_value,
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "secret set response: {body}");
    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/secrets/rotate",
            Some("test-token"),
            Some(json!({
                "scope": "stack",
                "stack": "web_app",
                "key": "API_KEY",
            })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "secret rotate response: {body}");

    let journal = AuditLogger::for_layout(layout).read_all()?;
    let events: Vec<_> = journal
        .iter()
        .filter(|event| event.kind == AuditKind::SecretChanged)
        .collect();
    assert_eq!(events.len(), 2);
    assert!(events.iter().all(|event| event.detail.contains("API_KEY")));
    let raw = std::fs::read_to_string(layout.journal_path())?;
    assert!(
        !raw.contains(secret_value),
        "journal must never contain secret values"
    );
    Ok(())
}
