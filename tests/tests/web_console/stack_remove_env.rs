//! F-03 regression coverage: stack removal materializes scoped `.env` files
//! for `docker compose down` and cleans them up on success and failure.

use std::process::Command;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use hl_secrets::{TotpSeed, VaultIdentity};
use homelab_d::DaemonContext;
use homelab_d::clock::now_unix;
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{ImageDeployer, app, call, manifest, request};

const CHILD_MARKER: &str = "HOMELAB_REMOVE_ENV_CHILD";
const CAPTURE_PATH: &str = "HOMELAB_REMOVE_ENV_CAPTURE";
const ARGV_PATH: &str = "HOMELAB_REMOVE_ENV_ARGV";
const FAIL_PATH: &str = "HOMELAB_REMOVE_ENV_FAIL";
const TEST_OK: &str = "remove_materializes_env_before_down_and_removes_it";
const TEST_FAIL: &str = "remove_failure_cleans_env_after_down";

#[tokio::test]
async fn remove_materializes_env_before_down_and_removes_it() -> Result<()> {
    if std::env::var_os(CHILD_MARKER).is_some() {
        return run_child(false).await;
    }
    run_parent(TEST_OK, false).await
}

#[tokio::test]
async fn remove_failure_cleans_env_after_down() -> Result<()> {
    if std::env::var_os(CHILD_MARKER).is_some() {
        return run_child(true).await;
    }
    run_parent(TEST_FAIL, true).await
}

async fn run_parent(test_name: &str, fail_compose: bool) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let bin = temp.path().join("bin");
    std::fs::create_dir_all(&bin)?;
    let capture = temp.path().join("captured.env");
    let argv = temp.path().join("argv.txt");
    let script = bin.join("docker");
    std::fs::write(
        &script,
        "#!/bin/sh\nprintf '%s\\n' \"$*\" > \"$HOMELAB_REMOVE_ENV_ARGV\"\ncompose=\"\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"-f\" ]; then\n    shift\n    compose=\"$1\"\n  fi\n  shift\ndone\nif [ -n \"$compose\" ]; then\n  envpath=$(grep -Eo \"[^ \\\"']*\\.env\" \"$compose\" | head -n 1)\n  if [ -n \"$envpath\" ]; then\n    cp \"$envpath\" \"$HOMELAB_REMOVE_ENV_CAPTURE\" 2>/dev/null || true\n  fi\nfi\nif [ \"$HOMELAB_REMOVE_ENV_FAIL\" = \"1\" ]; then exit 1; fi\nexit 0\n",
    )?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))?;
    let existing = std::env::var_os("PATH").unwrap_or_default();
    let mut entries = vec![bin];
    entries.extend(std::env::split_paths(&existing));
    let path = std::env::join_paths(entries)?;
    let output = Command::new(std::env::current_exe()?)
        .arg(test_name)
        .arg("--nocapture")
        .env(CHILD_MARKER, "1")
        .env(CAPTURE_PATH, &capture)
        .env(ARGV_PATH, &argv)
        .env(FAIL_PATH, if fail_compose { "1" } else { "0" })
        .env("PATH", path)
        .output()?;
    if !output.status.success() {
        anyhow::bail!(
            "child stack remove env test failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let captured = std::fs::read_to_string(&capture).with_context(|| {
        format!(
            "compose did not observe an env file at {}",
            capture.display()
        )
    })?;
    assert!(
        captured.contains("SYNTHETIC_KEY=dummy-value"),
        "compose down must observe the materialized stack secret: {captured}"
    );
    let args = std::fs::read_to_string(&argv)?;
    assert!(
        args.split_whitespace().any(|arg| arg == "down"),
        "remove must invoke compose down: {args}"
    );
    Ok(())
}

async fn run_child(fail_compose: bool) -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    let seed = TotpSeed::generate();
    hl_secrets::store_totp(layout, &identity, &seed)?;
    let mut config = manifest();
    if let Some(stack) = config.stacks.get_mut("web_app") {
        stack.secrets = vec!["SYNTHETIC_KEY".to_owned()];
    }
    std::fs::write(layout.manifest_path(), config.to_toml_string()?)?;
    let stack = config
        .stacks
        .get("web_app")
        .context("web_app stack missing from fixture")?
        .clone();
    let mut vault = hl_secrets::VaultData::new();
    vault.set_stack_secret("web_app", "SYNTHETIC_KEY", "dummy-value");
    let context = DaemonContext::new(layout.clone(), config, Arc::new(ImageDeployer::default()))?
        .with_vault(vault);
    hl_docker::write_stack_compose(layout, "web_app", &stack)?;
    let app = app(context);
    let code = seed.generate_code("node", "admin", now_unix())?;
    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/stacks/web_app/remove",
            Some("test-token"),
            Some(json!({ "code": code, "confirm": "web_app" })),
        )?,
    )
    .await?;
    if fail_compose {
        assert_eq!(
            status,
            StatusCode::INTERNAL_SERVER_ERROR,
            "remove failed: {body}"
        );
    } else {
        assert_eq!(status, StatusCode::OK, "remove failed: {body}");
        assert_eq!(body["removed"], json!(true));
    }
    assert!(
        !layout.stack_env_dir("web_app").exists(),
        "remove must clean the scoped .env after compose down on every path"
    );
    assert!(
        !layout.stack_env_file("web_app").exists(),
        "remove must also clean legacy env files on every path"
    );
    Ok(())
}
