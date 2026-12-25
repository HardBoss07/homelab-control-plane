//! Daemon maintenance status API.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use hl_core::homelab_uid_gid;
use homelab_tests::TestEnv;

use super::common::{ImageDeployer, app, call, context, manifest, request, request_from};

#[tokio::test]
async fn status_reports_the_last_integrity_check() -> Result<()> {
    let env = TestEnv::new()?;
    let context = context(&env, Arc::new(ImageDeployer::default()))?;
    context.mark_backup(1_700_000_000).await?;
    context.mark_verify(1_700_000_100, 12).await?;
    let app = app(context);

    let (status, body) = call(
        &app,
        request("GET", "/api/status", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["last_backup"], 1_700_000_000);
    assert_eq!(body["last_verify"], 1_700_000_100);
    assert_eq!(body["verified_snapshots"], 12);
    assert_eq!(
        body["backup_interval_secs"],
        homelab_d::scheduler::FALLBACK_BACKUP_INTERVAL_SECS
    );
    assert!(
        body["warnings"].as_array().is_some(),
        "the status report must always carry a warnings array: {body}"
    );
    Ok(())
}

#[tokio::test]
async fn status_surfaces_service_account_warnings() -> Result<()> {
    let env = TestEnv::new()?;
    let context = context(&env, Arc::new(ImageDeployer::default()))?;
    let app = app(context);
    let (status, body) = call(
        &app,
        request("GET", "/api/status", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let warnings = body["warnings"]
        .as_array()
        .context("warnings array missing from status report")?;
    // The host may or may not carry the service account, so the expectation
    // is cross-checked against the public resolver instead of assumed.
    match homelab_uid_gid() {
        Ok(_) => assert!(
            warnings.is_empty(),
            "a resolvable account must not warn: {body}"
        ),
        Err(error) => {
            let expected = error.to_string();
            assert!(
                !warnings.is_empty(),
                "a missing account must surface a warning: {body}"
            );
            assert!(
                warnings
                    .iter()
                    .any(|warning| warning.as_str().is_some_and(|text| text == expected)),
                "the warning must carry the resolver error: {body}"
            );
        }
    }
    Ok(())
}

#[tokio::test]
async fn status_reports_drift_rollback_and_health_fields() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    hl_cli::commands::apply::render_runtime(layout, &manifest(), &hl_secrets::VaultData::new())?;
    let target = hl_docker::standalone_file_path(layout, "web_app");
    let previous = target.with_file_name("compose.yml.previous");
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&target, "services: {}\n")?;
    std::fs::write(&previous, "services: {}\n")?;
    std::fs::write(
        layout.traefik_dynamic_path(),
        "http:\n  routers: {}\n  services: {}\n  middlewares: {}\n",
    )?;

    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, body) = call(
        &app,
        request("GET", "/api/status", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "status response: {body}");
    assert_eq!(body["drift"]["status"], "drifted");
    assert_eq!(body["drift"]["needs_repair"], true);
    assert_eq!(body["rollback"]["web_app"]["available"], true);
    assert!(body["rollback"]["web_app"]["snapshot"].is_string());
    assert_eq!(body["health"]["skipped"], false);
    assert!(body["health"]["available"].is_boolean());
    assert!(body["health"]["stacks"].is_array());
    Ok(())
}

#[tokio::test]
async fn healthz_is_unauthenticated_and_reports_readiness() -> Result<()> {
    let env = TestEnv::new()?;
    let context = context(&env, Arc::new(ImageDeployer::default()))?;
    let app = app(context);

    let (status, body) = call(&app, request("GET", "/healthz", None, None)?).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["status"], "ok");
    assert_eq!(body["node"], "node");
    assert_eq!(body["stacks"], 1);
    assert_eq!(body["manifest"], true);
    assert_eq!(body["state"], true);
    Ok(())
}

#[tokio::test]
async fn healthz_rejects_non_loopback_peers() -> Result<()> {
    let env = TestEnv::new()?;
    let context = context(&env, Arc::new(ImageDeployer::default()))?;
    let app = app(context);

    let request = request_from(
        "GET",
        "/healthz",
        None,
        None,
        std::net::SocketAddr::from(([100, 64, 0, 2], 40000)),
    )?;
    let (status, body) = call(&app, request).await?;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["status"], "forbidden");
    Ok(())
}
