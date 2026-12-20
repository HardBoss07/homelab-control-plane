//! Concurrent bearer failure persistence, cooldown, and stale-write guards.

use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use homelab_d::web::AUTH_MAX_FAILURES;
use homelab_tests::TestEnv;

use super::common::{ImageDeployer, app, call, context, request};

fn join_error(error: tokio::task::JoinError) -> anyhow::Error {
    anyhow::anyhow!("auth task failed: {error}")
}

async fn bad_request(app: axum::Router) -> Result<StatusCode> {
    let (status, _) = call(&app, request("GET", "/api/routes", Some("wrong"), None)?).await?;
    Ok(status)
}

fn common_app(env: &TestEnv) -> Result<axum::Router> {
    Ok(app(context(env, Arc::new(ImageDeployer::default()))?))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_failures_serialize_and_trigger_a_persistent_cooldown() -> Result<()> {
    let env = TestEnv::new()?;
    let app = common_app(&env)?;
    let storm = AUTH_MAX_FAILURES + 4;
    let mut tasks = Vec::new();
    for _ in 0..storm {
        let app = app.clone();
        tasks.push(tokio::spawn(async move { bad_request(app).await }));
    }
    let mut unauthorized = 0;
    let mut throttled = 0;
    for task in tasks {
        match task.await.map_err(join_error)?? {
            StatusCode::UNAUTHORIZED => unauthorized += 1,
            StatusCode::TOO_MANY_REQUESTS => throttled += 1,
            other => return Err(anyhow::anyhow!("unexpected auth status {other}")),
        }
    }
    assert_eq!(unauthorized, AUTH_MAX_FAILURES as usize);
    assert_eq!(throttled, 4);
    let restarted = common_app(&env)?;
    let (status, _) = call(
        &restarted,
        request("GET", "/api/routes", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(
        status,
        StatusCode::TOO_MANY_REQUESTS,
        "cooldown set by concurrent failures must survive a restart"
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_failures_leave_the_latest_count_on_disk() -> Result<()> {
    let env = TestEnv::new()?;
    let app = common_app(&env)?;
    let mut tasks = Vec::new();
    for _ in 0..AUTH_MAX_FAILURES - 1 {
        let app = app.clone();
        tasks.push(tokio::spawn(async move { bad_request(app).await }));
    }
    for task in tasks {
        assert_eq!(task.await.map_err(join_error)??, StatusCode::UNAUTHORIZED);
    }
    let restarted = common_app(&env)?;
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
        "all concurrent failures must be persisted before the restart"
    );
    Ok(())
}

#[tokio::test]
async fn failed_auth_save_is_retried_by_the_next_persist() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let auth_path = env.layout().runtime_dir().join("web-auth.json");
    std::fs::create_dir(&auth_path)?;
    let (status, _) = call(&app, request("GET", "/api/routes", Some("wrong"), None)?).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    std::fs::remove_dir(&auth_path)?;
    let (status, _) = call(&app, request("GET", "/api/routes", Some("wrong"), None)?).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let text = std::fs::read_to_string(&auth_path)?;
    let value: serde_json::Value = serde_json::from_str(&text)?;
    assert_eq!(value["failures"], 2);
    Ok(())
}
