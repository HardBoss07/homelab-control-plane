//! Web plan endpoint: ingress drift, DNS plan field, and stack planning.

use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use homelab_tests::TestEnv;

use super::common::{ImageDeployer, app, call, context, manifest, request};

#[tokio::test]
async fn web_plan_reports_ingress_drift() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let manifest = manifest();
    hl_cli::commands::apply::render_runtime(layout, &manifest, &hl_secrets::VaultData::new())?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(&app, request("GET", "/api/plan", Some("test-token"), None)?).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["changed"], false,
        "rendered runtime must have no drift: {body}"
    );
    assert_eq!(body["ingress"]["current_present"], true);

    // Introduce dynamic.yml drift without touching stacks or secrets.
    std::fs::write(
        layout.traefik_dynamic_path(),
        "http:\n  routers: {}\n  services: {}\n  middlewares: {}\n",
    )?;
    let (status, body) = call(&app, request("GET", "/api/plan", Some("test-token"), None)?).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["changed"], true,
        "ingress drift must mark the plan changed: {body}"
    );
    assert!(
        body["ingress"]["routers_added"]
            .as_array()
            .is_some_and(|rows| !rows.is_empty()),
        "ingress drift must list added routers: {body}"
    );
    Ok(())
}

#[tokio::test]
async fn web_plan_includes_dns_field() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(&app, request("GET", "/api/plan", Some("test-token"), None)?).await?;
    assert_eq!(status, StatusCode::OK);
    assert!(body["dns"].is_object(), "plan must include dns: {body}");
    assert_eq!(body["dns"]["skipped"], true);
    assert!(body["dns"]["reason"].is_string());
    assert!(body["dns"]["changes"].is_array());
    assert!(body["stacks"].is_array());
    Ok(())
}
