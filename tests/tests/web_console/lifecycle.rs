//! WEB-13: lifecycle start materializes and removes the scoped `.env`.

use std::process::Command;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use hl_secrets::{VaultData, VaultIdentity};
use homelab_d::DaemonContext;
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{ImageDeployer, app, call, manifest, request};

const CHILD_MARKER: &str = "HOMELAB_LIFECYCLE_ENV_CHILD";
const CAPTURE_PATH: &str = "HOMELAB_LIFECYCLE_ENV_CAPTURE";
const ARGV_PATH: &str = "HOMELAB_LIFECYCLE_ARGV_CAPTURE";
const TEST_NAME: &str = "lifecycle_start_materializes_env_before_compose_and_removes_it";

#[tokio::test]
async fn lifecycle_start_materializes_env_before_compose_and_removes_it() -> Result<()> {
    if std::env::var_os(CHILD_MARKER).is_some() {
        return run_child().await;
    }
    let temp = tempfile::tempdir()?;
    let bin = temp.path().join("bin");
    std::fs::create_dir_all(&bin)?;
    let capture = temp.path().join("captured.env");
    let argv = temp.path().join("argv.txt");
    let script = bin.join("docker");
    std::fs::write(
        &script,
        "#!/bin/sh\nprintf '%s\\n' \"$*\" > \"$HOMELAB_LIFECYCLE_ARGV_CAPTURE\"\ncompose=\"\"\nwhile [ $# -gt 0 ]; do\n  if [ \"$1\" = \"-f\" ]; then\n    shift\n    compose=\"$1\"\n  fi\n  shift\ndone\nif [ -n \"$compose\" ]; then\n  envpath=$(grep -Eo \"[^ \\\"']*\\.env\" \"$compose\" | head -n 1)\n  if [ -n \"$envpath\" ]; then\n    cp \"$envpath\" \"$HOMELAB_LIFECYCLE_ENV_CAPTURE\" 2>/dev/null || true\n  fi\nfi\nexit 0\n",
    )?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))?;
    let existing = std::env::var_os("PATH").unwrap_or_default();
    let mut entries = vec![bin];
    entries.extend(std::env::split_paths(&existing));
    let path = std::env::join_paths(entries)?;
    let output = Command::new(std::env::current_exe()?)
        .arg(TEST_NAME)
        .arg("--nocapture")
        .env(CHILD_MARKER, "1")
        .env(CAPTURE_PATH, &capture)
        .env(ARGV_PATH, &argv)
        .env("PATH", path)
        .output()?;
    if !output.status.success() {
        anyhow::bail!(
            "child lifecycle test failed\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let captured = std::fs::read_to_string(&capture).with_context(|| {
        format!(
            "compose did not observe a scoped .env at {}",
            capture.display()
        )
    })?;
    assert!(
        captured.contains("DATABASE_URL=postgres://user:pass@db/app"),
        "compose must observe the materialized stack secret: {captured}"
    );
    let args = std::fs::read_to_string(&argv)?;
    assert!(
        !args.contains("--env-file"),
        "compose must reference per-service env_file entries instead of --env-file: {args}"
    );
    assert!(
        args.split_whitespace().any(|arg| arg == "up"),
        "lifecycle start must invoke compose up: {args}"
    );
    Ok(())
}

async fn run_child() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    let mut vault = VaultData::new();
    vault.set_stack_secret("web_app", "DATABASE_URL", "postgres://user:pass@db/app");
    hl_secrets::save_vault(layout, &identity, &vault)?;
    let mut config = manifest();
    if let Some(stack) = config.stacks.get_mut("web_app") {
        stack.secrets = vec!["DATABASE_URL".to_owned()];
    }
    std::fs::write(layout.manifest_path(), config.to_toml_string()?)?;
    let stack = config
        .stacks
        .get("web_app")
        .context("web_app stack missing from fixture")?
        .clone();
    hl_docker::write_stack_compose(layout, "web_app", &stack)?;
    let context = DaemonContext::new(layout.clone(), config, Arc::new(ImageDeployer::default()))?
        .use_ephemeral_secrets();
    let app = app(context);
    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/stacks/web_app/start",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "lifecycle start failed: {body}");
    assert_eq!(body["applied"], json!(true));
    assert!(
        !layout.stack_env_dir("web_app").exists(),
        "lifecycle start must remove the scoped .env after compose"
    );
    Ok(())
}
