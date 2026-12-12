//! Daemon maintenance status API.

use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use homelab_tests::TestEnv;

use super::common::{ImageDeployer, app, call, context, request};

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
    Ok(())
}
