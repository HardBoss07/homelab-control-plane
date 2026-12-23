//! WEB-15: web apply parity for ingress finalize, warnings, and no-start.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use homelab_d::DaemonContext;
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{ImageDeployer, app, call, manifest, request};

#[tokio::test]
async fn web_apply_warns_missing_secrets_and_finalizes_ingress() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut config = manifest();
    let stack = config
        .stacks
        .get_mut("web_app")
        .context("web_app stack missing from fixture")?;
    stack.secrets = vec!["API_KEY".to_owned()];
    let deployer = Arc::new(ImageDeployer::default());
    let context = DaemonContext::new(layout.clone(), config, deployer.clone())?;
    let app = app(context);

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
    assert_eq!(status, StatusCode::OK, "apply response: {body}");
    let warnings = body["warnings"]
        .as_array()
        .context("warnings array missing from apply response")?;
    assert!(
        warnings
            .iter()
            .any(|warning| warning == "stack 'web_app' is missing 1 vault secret key(s)"),
        "missing secret warning absent: {body}"
    );
    assert_eq!(body["ingress_finalized"], true);
    assert_eq!(body["no_start"], false);
    assert!(layout.traefik_dynamic_path().is_file());
    let drift = hl_ingress::check_local_drift(layout, &manifest())?;
    assert!(
        matches!(drift, hl_ingress::DriftStatus::InSync { .. }),
        "apply must finalize ingress to match the manifest"
    );
    let images = deployer
        .images
        .lock()
        .map_err(|_| anyhow::anyhow!("deployer image lock poisoned"))?;
    assert_eq!(images.len(), 1, "normal apply must deploy the stack once");
    assert!(body["health"].is_object(), "health summary missing: {body}");
    Ok(())
}

#[tokio::test]
async fn web_apply_no_start_renders_without_starting_containers() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let deployer = Arc::new(ImageDeployer::default());
    let context = DaemonContext::new(layout.clone(), manifest(), deployer.clone())?;
    let app = app(context);

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/apply",
            Some("test-token"),
            Some(json!({ "stack": "web_app", "no_start": true })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "apply response: {body}");
    assert_eq!(body["no_start"], true);
    assert_eq!(body["applied"], json!([]));
    assert_eq!(body["rendered"], json!(["web_app"]));
    assert_eq!(body["health"]["skipped"], true);
    assert!(hl_docker::standalone_file_path(layout, "web_app").is_file());
    assert!(layout.traefik_dynamic_path().is_file());
    assert!(
        !layout.runtime_env_dir().join("web_app.env").exists(),
        "no_start render must remove the scoped env file"
    );
    let images = deployer
        .images
        .lock()
        .map_err(|_| anyhow::anyhow!("deployer image lock poisoned"))?;
    assert!(
        images.is_empty(),
        "no_start must not deploy or start containers"
    );
    Ok(())
}
