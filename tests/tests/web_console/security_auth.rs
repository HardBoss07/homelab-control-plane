//! Bearer token failure cooldown: repeated wrong tokens throttle valid
//! traffic, and the failure count survives a daemon restart.

use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use homelab_d::web::AUTH_MAX_FAILURES;
use homelab_tests::TestEnv;

use super::common::{ImageDeployer, app, call, context, request};

#[tokio::test]
async fn repeated_bad_tokens_trigger_a_cooldown() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, _) = call(
        &app,
        request("GET", "/api/routes", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);

    for _ in 0..AUTH_MAX_FAILURES {
        let (status, _) = call(&app, request("GET", "/api/routes", Some("wrong"), None)?).await?;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    let (status, _) = call(
        &app,
        request("GET", "/api/routes", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(
        status,
        StatusCode::TOO_MANY_REQUESTS,
        "valid traffic must be throttled after repeated failures"
    );
    Ok(())
}

#[tokio::test]
async fn bearer_failure_count_survives_a_restart() -> Result<()> {
    let env = TestEnv::new()?;
    let first = app(context(&env, Arc::new(ImageDeployer::default()))?);

    for _ in 0..AUTH_MAX_FAILURES - 1 {
        let (status, _) = call(&first, request("GET", "/api/routes", Some("wrong"), None)?).await?;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    let restarted = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, _) = call(
        &restarted,
        request("GET", "/api/routes", Some("wrong"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = call(
        &restarted,
        request("GET", "/api/routes", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(
        status,
        StatusCode::TOO_MANY_REQUESTS,
        "the failure count must survive the restart"
    );
    Ok(())
}
