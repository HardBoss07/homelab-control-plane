//! Bearer failure counters persist across daemon restarts.

use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use homelab_d::web::AUTH_MAX_FAILURES;
use homelab_tests::TestEnv;

use super::common::{ImageDeployer, app, call, context, request};

#[tokio::test]
async fn successful_auth_clears_persisted_failures() -> Result<()> {
    let env = TestEnv::new()?;
    let first = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, _) = call(&first, request("GET", "/api/routes", Some("wrong"), None)?).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let restarted = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, _) = call(
        &restarted,
        request("GET", "/api/routes", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);

    let third = app(context(&env, Arc::new(ImageDeployer::default()))?);
    for _ in 0..AUTH_MAX_FAILURES - 1 {
        let (status, _) = call(&third, request("GET", "/api/routes", Some("wrong"), None)?).await?;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, _) = call(
        &third,
        request("GET", "/api/routes", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(
        status,
        StatusCode::OK,
        "a successful login must reset the persisted counter"
    );
    Ok(())
}
