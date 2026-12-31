//! F-19: `GET /api/stacks` exposes live container state and falls back to
//! `"unknown"` without failing the listing when Docker is unavailable.

use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use homelab_d::health::classify_state_output;
use homelab_tests::TestEnv;

use super::common::{ImageDeployer, app, call, context, request};

const MODE_ENV: &str = "HOMELAB_STACK_STATUS_MODE";
const TEST_NAME: &str = "stack_status_reports_known_state_and_unknown_fallback";

#[tokio::test]
async fn stack_status_reports_known_state_and_unknown_fallback() -> Result<()> {
    if let Ok(mode) = std::env::var(MODE_ENV) {
        return run_child(&mode).await;
    }
    run_parent("running").await?;
    run_parent("unknown").await
}

async fn run_parent(mode: &str) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let bin = temp.path().join("bin");
    std::fs::create_dir_all(&bin)?;
    let script = bin.join("docker");
    let body = if mode == "running" {
        "#!/bin/sh\ncase \"$1\" in\n  compose) echo cid123; exit 0 ;;\n  inspect) echo 'running|healthy'; exit 0 ;;\n  *) exit 1 ;;\nesac\n"
    } else {
        "#!/bin/sh\nexit 1\n"
    };
    std::fs::write(&script, body)?;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))?;
    let existing = std::env::var_os("PATH").unwrap_or_default();
    let mut entries = vec![bin];
    entries.extend(std::env::split_paths(&existing));
    let path = std::env::join_paths(entries)?;
    let output = Command::new(std::env::current_exe()?)
        .arg(TEST_NAME)
        .arg("--nocapture")
        .env(MODE_ENV, mode)
        .env("PATH", path)
        .output()?;
    if !output.status.success() {
        anyhow::bail!(
            "child stack status test failed ({mode})\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    Ok(())
}

async fn run_child(mode: &str) -> Result<()> {
    let env = TestEnv::new()?;
    std::fs::create_dir_all(env.layout().runtime_stack_dir("web_app"))?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, body) = call(
        &app,
        request("GET", "/api/stacks", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "stacks listing failed: {body}");
    let stacks = body["stacks"].as_array().context("stacks array missing")?;
    assert!(
        !stacks.is_empty(),
        "fixture must include at least one stack"
    );
    let expected = if mode == "running" {
        "healthy"
    } else {
        "unknown"
    };
    for entry in stacks {
        assert_eq!(
            entry["status"],
            expected,
            "stack '{}' carried unexpected status: {entry}",
            entry["name"].as_str().unwrap_or("?")
        );
    }
    Ok(())
}

#[test]
fn classify_state_output_covers_running_healthy_and_degraded_states() {
    assert_eq!(classify_state_output("running|"), "running");
    assert_eq!(classify_state_output("running|healthy"), "healthy");
    assert_eq!(classify_state_output("running|starting"), "starting");
    assert_eq!(classify_state_output("running|unhealthy"), "unhealthy");
    assert_eq!(
        classify_state_output("running|healthy\nexited|"),
        "degraded"
    );
    assert_eq!(classify_state_output("restarting|"), "restarting");
    assert_eq!(classify_state_output("exited|"), "stopped");
    assert_eq!(classify_state_output(""), "stopped");
}
