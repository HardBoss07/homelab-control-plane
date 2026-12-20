//! Auth persistence recovery cases: 0600 file permissions, corrupt and
//! unreadable state recovery, and cooldown lock timestamp semantics.

use std::sync::Arc;

use anyhow::{Context as _, Result};
use axum::http::StatusCode;
use homelab_d::web::{AUTH_COOLDOWN_SECS, AUTH_MAX_FAILURES};
use homelab_tests::TestEnv;
use serde_json::json;

use super::auth_persistence::{auth_lag, auth_path, persisted_count, temp_path};
use super::common::{ImageDeployer, app, call, context, request};

#[tokio::test]
async fn auth_state_file_is_written_with_restricted_permissions() -> Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    call(&app, request("GET", "/api/routes", Some("wrong"), None)?).await?;
    let mode = std::fs::metadata(auth_path(&env))?.mode() & 0o777;
    assert_eq!(mode, 0o600, "web-auth.json must be daemon-private");
    // A legacy over-permissive file is repaired by the next atomic write.
    std::fs::set_permissions(auth_path(&env), std::fs::Permissions::from_mode(0o644))?;
    call(&app, request("GET", "/api/routes", Some("wrong"), None)?).await?;
    let mode = std::fs::metadata(auth_path(&env))?.mode() & 0o777;
    assert_eq!(mode, 0o600, "the next write must restore 0600");
    assert!(
        !temp_path(&env).exists(),
        "no atomic-write temp file may leak after a successful write"
    );
    Ok(())
}

#[tokio::test]
async fn corrupt_or_unreadable_auth_state_starts_clean_and_recovers() -> Result<()> {
    let env = TestEnv::new()?;
    // Corrupt JSON: startup must not panic and the next write must repair.
    std::fs::write(auth_path(&env), "{ not json")?;
    let first = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, _) = call(&first, request("GET", "/api/routes", Some("wrong"), None)?).await?;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "corrupt state must not wedge auth"
    );
    assert_eq!(persisted_count(&env)?["failures"], 1);
    // Unreadable path: a directory at the state path also starts clean.
    std::fs::remove_file(auth_path(&env))?;
    std::fs::create_dir(auth_path(&env))?;
    let second = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, _) = call(&second, request("GET", "/api/routes", Some("wrong"), None)?).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // The rename cannot land over a directory, so the lag signal must fire.
    let (_, body) = call(&second, request("GET", "/healthz", None, None)?).await?;
    assert_eq!(auth_lag(&body)["lagging"], true);
    // Removing the obstruction lets the same store retry and repair.
    std::fs::remove_dir(auth_path(&env))?;
    let (status, _) = call(&second, request("GET", "/api/routes", Some("wrong"), None)?).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    // In-memory counted two failures; the repaired file reflects the store.
    assert_eq!(persisted_count(&env)?["failures"], 2);
    let (_, body) = call(&second, request("GET", "/healthz", None, None)?).await?;
    assert_eq!(
        auth_lag(&body)["lagging"],
        false,
        "retry must clear the lag signal"
    );
    Ok(())
}

#[tokio::test]
async fn cooldown_lock_stays_unix_seconds_and_expired_locks_do_not_stick() -> Result<()> {
    let env = TestEnv::new()?;
    let live = app(context(&env, Arc::new(ImageDeployer::default()))?);
    for _ in 0..AUTH_MAX_FAILURES {
        let (status, _) = call(&live, request("GET", "/api/routes", Some("wrong"), None)?).await?;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let value = persisted_count(&env)?;
    assert_eq!(
        value["failures"], 0,
        "the lock resets the visible failure count"
    );
    let now = homelab_d::clock::now_unix();
    let locked = value["locked_until"]
        .as_u64()
        .context("missing locked_until")?;
    assert!(
        locked >= now.saturating_add(AUTH_COOLDOWN_SECS.saturating_sub(5))
            && locked <= now.saturating_add(AUTH_COOLDOWN_SECS.saturating_add(5)),
        "locked_until must stay a unix-seconds timestamp about one cooldown ahead"
    );
    // An expired persisted lock must not stick across a restart.
    std::fs::write(
        auth_path(&env),
        json!({ "failures": 0, "locked_until": now.saturating_sub(1) }).to_string(),
    )?;
    let expired_store = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, _) = call(
        &expired_store,
        request("GET", "/api/routes", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "an expired lock must not stick");
    // A future persisted lock throttles immediately via the monotonic deadline.
    std::fs::write(
        auth_path(&env),
        json!({ "failures": 0, "locked_until": now.saturating_add(AUTH_COOLDOWN_SECS + 300) })
            .to_string(),
    )?;
    let locked_store = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, _) = call(
        &locked_store,
        request("GET", "/api/routes", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    Ok(())
}

#[tokio::test]
async fn corrupt_max_lock_timestamp_stays_locked_without_panicking() -> Result<()> {
    let env = TestEnv::new()?;
    // A corrupt maximum timestamp must anchor to a clamped monotonic deadline:
    // startup must not overflow, and the account must stay locked rather than
    // silently unlocking.
    std::fs::write(
        auth_path(&env),
        json!({ "failures": 0, "locked_until": 18446744073709551615_u64 }).to_string(),
    )?;
    let store = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, _) = call(
        &store,
        request("GET", "/api/routes", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    Ok(())
}
