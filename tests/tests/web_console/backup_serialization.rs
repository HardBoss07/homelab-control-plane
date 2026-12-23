//! WEB-10 parity: concurrent backup runs serialize on the shared daemon
//! lock that also guards the scheduler pass. The fake runner and setup
//! helpers live in backup_policy.rs.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::Result;
use axum::http::StatusCode;
use homelab_d::clock::now_unix;
use homelab_tests::TestEnv;
use serde_json::json;

use super::backup_policy::{BackupRunner, code, manifest_with_backup, setup};
use super::common::{call, request};

#[tokio::test]
async fn concurrent_backup_runs_serialize() -> Result<()> {
    let env = TestEnv::new()?;
    let runner = Arc::new(BackupRunner::default());
    let (app, seed) = setup(&env, manifest_with_backup(true), runner.clone())?;

    // Two different codes stay inside the one-step skew window while keeping
    // distinct replay keys, so both requests pass the TOTP gate.
    let now = now_unix();
    let req_a = request(
        "POST",
        "/api/backup",
        Some("test-token"),
        Some(json!({ "totp": code(&seed, now)? })),
    )?;
    let req_b = request(
        "POST",
        "/api/backup",
        Some("test-token"),
        Some(json!({ "totp": code(&seed, now + 30)? })),
    )?;
    let (first, second) = tokio::join!(call(&app, req_a), call(&app, req_b));
    let (status_a, body_a) = first?;
    let (status_b, body_b) = second?;
    assert_eq!(status_a, StatusCode::OK);
    assert_eq!(status_b, StatusCode::OK);
    assert_eq!(body_a["backup"], true);
    assert_eq!(body_b["backup"], true);
    assert_eq!(
        runner.max_active.load(Ordering::SeqCst),
        1,
        "concurrent backup runs must serialize on the shared lock"
    );
    assert_eq!(
        runner.runs.load(Ordering::SeqCst),
        6,
        "both backups must complete backup, verify, and retention"
    );
    Ok(())
}
