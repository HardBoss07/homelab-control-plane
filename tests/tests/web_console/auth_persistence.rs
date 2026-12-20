//! Auth persistence hardening: revision convergence, retry catch-up, and the
//! health lag signal. File-permission and recovery cases live in the
//! sibling `auth_persistence_recovery` module.

use std::sync::Arc;

use anyhow::{Context as _, Result};
use axum::http::StatusCode;
use homelab_tests::TestEnv;
use serde_json::Value;

use super::common::{ImageDeployer, app, call, context, request};

pub(super) fn auth_path(env: &TestEnv) -> std::path::PathBuf {
    env.layout().runtime_dir().join("web-auth.json")
}

pub(super) fn temp_path(env: &TestEnv) -> std::path::PathBuf {
    env.layout().runtime_dir().join("web-auth.json.tmp")
}

/// A directory at the atomic-write temp sibling makes every save fail fast
/// while reads of web-auth.json keep working.
fn block_writes(env: &TestEnv) -> Result<()> {
    std::fs::create_dir(temp_path(env)).context("failed to block auth state writes")?;
    Ok(())
}

fn unblock_writes(env: &TestEnv) -> Result<()> {
    std::fs::remove_dir(temp_path(env)).context("failed to unblock auth state writes")?;
    Ok(())
}

async fn bad_request(app: axum::Router) -> Result<StatusCode> {
    let (status, _) = call(&app, request("GET", "/api/routes", Some("wrong"), None)?).await?;
    Ok(status)
}

fn join_error(error: tokio::task::JoinError) -> anyhow::Error {
    anyhow::anyhow!("auth task failed: {error}")
}

pub(super) fn auth_lag(body: &Value) -> &Value {
    &body["auth_persistence"]
}

pub(super) fn persisted_count(env: &TestEnv) -> Result<Value> {
    let text = std::fs::read_to_string(auth_path(env))?;
    serde_json::from_str(&text).context("web-auth.json must stay valid JSON")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_failures_converge_to_the_latest_revision_and_clear_lag() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let mut tasks = Vec::new();
    for _ in 0..3 {
        let app = app.clone();
        tasks.push(tokio::spawn(async move { bad_request(app).await }));
    }
    for task in tasks {
        assert_eq!(task.await.map_err(join_error)??, StatusCode::UNAUTHORIZED);
    }
    // Every persist must land: the highest revision wins, stale ones skip.
    let (_, body) = call(&app, request("GET", "/healthz", None, None)?).await?;
    let lag = auth_lag(&body);
    assert_eq!(lag["lagging"], false);
    assert_eq!(lag["last_write_failed"], false);
    let persisted = lag["persisted_revision"]
        .as_u64()
        .context("missing persisted_revision")?;
    let current = lag["current_revision"]
        .as_u64()
        .context("missing current_revision")?;
    assert_eq!(persisted, current, "persistence must catch up with memory");
    assert_eq!(persisted, 3, "three failures must converge on disk");
    assert_eq!(persisted_count(&env)?["failures"], 3);
    Ok(())
}

#[tokio::test]
async fn failed_writes_never_clobber_the_persisted_revision() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, _) = call(&app, request("GET", "/api/routes", Some("wrong"), None)?).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // Baseline revision is on disk; block the atomic-write temp sibling.
    block_writes(&env)?;
    let (status, _) = call(&app, request("GET", "/api/routes", Some("wrong"), None)?).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // The failed write must leave the older revision untouched, not clobbered.
    assert_eq!(persisted_count(&env)?["failures"], 1);
    let (_, body) = call(&app, request("GET", "/healthz", None, None)?).await?;
    let lag = auth_lag(&body);
    assert_eq!(lag["lagging"], true);
    assert_eq!(lag["last_write_failed"], true);
    assert_eq!(lag["persisted_revision"], 1);
    assert!(
        lag["current_revision"]
            .as_u64()
            .context("missing current_revision")?
            >= 2
    );
    // Unblocking lets the next event retry and catch up cleanly. The failed
    // write lost nothing: in-memory state persisted fully on the next event.
    unblock_writes(&env)?;
    let (status, _) = call(&app, request("GET", "/api/routes", Some("wrong"), None)?).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(persisted_count(&env)?["failures"], 3);
    let (_, body) = call(&app, request("GET", "/healthz", None, None)?).await?;
    assert_eq!(auth_lag(&body)["lagging"], false);
    Ok(())
}

#[tokio::test]
async fn persistence_lag_warning_activates_on_failure_and_clears_on_recovery() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (_, body) = call(&app, request("GET", "/healthz", None, None)?).await?;
    assert_eq!(
        auth_lag(&body)["lagging"],
        false,
        "fresh store starts clean"
    );
    block_writes(&env)?;
    call(&app, request("GET", "/api/routes", Some("wrong"), None)?).await?;
    let (_, body) = call(&app, request("GET", "/healthz", None, None)?).await?;
    assert_eq!(
        auth_lag(&body)["lagging"],
        true,
        "a failed write must flag the lag"
    );
    assert_eq!(auth_lag(&body)["last_write_failed"], true);
    unblock_writes(&env)?;
    call(&app, request("GET", "/api/routes", Some("wrong"), None)?).await?;
    let (_, body) = call(&app, request("GET", "/healthz", None, None)?).await?;
    assert_eq!(
        auth_lag(&body)["lagging"],
        false,
        "recovery must clear the flag"
    );
    assert_eq!(auth_lag(&body)["last_write_failed"], false);
    Ok(())
}

#[tokio::test]
async fn failed_persistence_then_retry_does_not_stall_auth() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    // Two failures with persistence blocked: memory keeps the state, disk lags.
    block_writes(&env)?;
    for _ in 0..2 {
        let (status, _) = call(&app, request("GET", "/api/routes", Some("wrong"), None)?).await?;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (_, body) = call(&app, request("GET", "/healthz", None, None)?).await?;
    assert_eq!(auth_lag(&body)["lagging"], true);
    unblock_writes(&env)?;
    // The retry must persist the full in-memory state, not lose cooldown state.
    let (status, _) = call(&app, request("GET", "/api/routes", Some("wrong"), None)?).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(persisted_count(&env)?["failures"], 3);
    // A successful login must still reset cleanly afterwards.
    let (status, _) = call(
        &app,
        request("GET", "/api/routes", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(persisted_count(&env)?["failures"], 0);
    let (status, _) = call(&app, request("GET", "/api/routes", Some("wrong"), None)?).await?;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "auth must not stall after retries"
    );
    Ok(())
}
