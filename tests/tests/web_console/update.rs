//! Manual update endpoint: auth, stack validation, and update details.

use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use hl_core::{Manifest, UpdateMode, UpdatePolicy};
use homelab_d::DaemonContext;
use homelab_tests::TestEnv;

use super::common::{ImageDeployer, app, call, manifest, request};

fn pinned_manifest() -> Manifest {
    let mut manifest = manifest();
    if let Some(stack) = manifest.stacks.get_mut("web_app") {
        stack.update = UpdatePolicy {
            mode: UpdateMode::PinnedDigest,
            schedule: None,
            pre_update_backup: false,
            health_timeout_secs: 10,
        };
    }
    manifest
}

#[tokio::test]
async fn manual_update_returns_details_for_pinned_stack() -> Result<()> {
    let env = TestEnv::new()?;
    let deployer = Arc::new(ImageDeployer::default());
    let context = DaemonContext::new(env.layout().clone(), pinned_manifest(), deployer)?;
    let app = app(context);

    let (status, body) = call(
        &app,
        request("POST", "/api/update/web_app", Some("test-token"), None)?,
    )
    .await?;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["stack"], "web_app");
    assert_eq!(body["digest"], "sha256:next");
    assert_eq!(body["changed"], true);
    assert_eq!(body["rolled_back"], false);
    Ok(())
}

#[tokio::test]
async fn manual_update_rejects_unauthorized_invalid_and_unknown_stacks() -> Result<()> {
    let env = TestEnv::new()?;
    let deployer = Arc::new(ImageDeployer::default());
    let context = DaemonContext::new(env.layout().clone(), pinned_manifest(), deployer)?;
    let app = app(context);

    let (status, _) = call(&app, request("POST", "/api/update/web_app", None, None)?).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = call(
        &app,
        request("POST", "/api/update/Bad", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = call(
        &app,
        request("POST", "/api/update/missing", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::NOT_FOUND);
    Ok(())
}
