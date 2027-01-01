//! Offline validation for the live verification suite.

#[path = "verify_live/stubs.rs"]
mod stubs;
#[path = "verify_live/support.rs"]
mod support;

use anyhow::{Context, Result};
use std::io::Write;
use std::process::{Command, Stdio};
use stubs::FIXTURE_SECRET;
use support::{bash_available, helper_path, python_program, run_live_fixture, script_path};

#[test]
fn script_is_lf_and_keeps_the_secret_guardrails() -> Result<()> {
    let script = script_path()?;
    let bytes = std::fs::read(&script)?;
    assert!(
        !bytes.windows(2).any(|pair| pair == b"\r\n"),
        "scripts/verify-live.sh must use LF line endings"
    );
    let text = String::from_utf8(bytes)?;
    assert!(text.contains("set -euo pipefail"));
    assert!(text.contains("--json"));
    assert!(text.contains("--continue"));
    assert!(text.contains("stat -c '%a %U:%G'"));
    assert!(!text.contains("cat \"$ROOT/secrets"));
    assert!(!text.contains("cat \"$ENV_DIR"));
    Ok(())
}

#[test]
fn script_passes_bash_syntax_check() -> Result<()> {
    if !bash_available() {
        return Ok(());
    }
    let source = std::fs::read(script_path()?)?;
    let mut child = Command::new("bash")
        .args(["-n", "-s"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("spawn bash -n")?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(&source)?;
    }
    let output = child.wait_with_output()?;
    assert!(
        output.status.success(),
        "bash -n failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

#[test]
fn manifest_parser_classifies_routes_and_env_stacks() -> Result<()> {
    let python = match python_program() {
        Some(program) => program,
        None => return Ok(()),
    };
    let temp = tempfile::TempDir::new()?;
    let manifest = temp.path().join("homelab.toml");
    std::fs::copy(
        support::repo_root()?.join("example.homelab.toml"),
        &manifest,
    )?;
    let output = Command::new(python)
        .arg(helper_path()?)
        .arg("parse")
        .arg(&manifest)
        .output()
        .context("run manifest parser")?;
    assert!(
        output.status.success(),
        "parser failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout)?;
    assert!(stdout.contains("META\tdomain\texample.com"));
    assert!(stdout.contains("META\ttailscale_ip\t100.64.0.10"));
    assert!(stdout.contains("ROUTE\tweb_app\tpublic\tapp.example.com\tfrontend\t3000"));
    assert!(stdout.contains("ROUTE\tjellyfin\ttailscale\tmedia.example.com\tjellyfin\t8096"));
    assert!(stdout.contains("ROUTE\tportainer\tzero-trust\tadmin.example.com\tportainer\t9000"));
    assert!(stdout.contains("SERVICE\tweb_app\tdb"));
    assert!(stdout.contains("ENVSTACK\tweb_app"));
    Ok(())
}

#[test]
fn unset_homelab_root_never_triggers_unbound_variable() -> Result<()> {
    let script = script_path()?;
    let text = std::fs::read_to_string(&script)?;
    for line in text.lines() {
        assert!(
            !line.contains("$HOMELAB_ROOT"),
            "HOMELAB_ROOT must use a default expansion in: {line}"
        );
    }
    if !bash_available() {
        return Ok(());
    }

    let temp = tempfile::TempDir::new()?;
    let stubs = temp.path().join("stubs");
    let logs = temp.path().join("logs");
    let env_dir = temp.path().join("env");
    std::fs::create_dir_all(&stubs)?;
    std::fs::create_dir_all(&logs)?;
    std::fs::create_dir_all(&env_dir)?;
    stubs::write_stubs(&stubs)?;

    let existing_path = std::env::var_os("PATH").unwrap_or_default();
    let mut entries = vec![stubs.clone()];
    entries.extend(std::env::split_paths(&existing_path));
    let combined_path = std::env::join_paths(entries)?;
    let mut command = Command::new("bash");
    command
        .arg(&script)
        .args(["--log-dir"])
        .arg(&logs)
        .args(["--json", "--continue"])
        .env_remove("HOMELAB_ROOT")
        .env("HOMELAB_RUNTIME_ENV_DIR", &env_dir)
        .env("PATH", combined_path);
    if let Some(python) = python_program() {
        command.env("HOMELAB_VERIFY_PYTHON", python);
    }
    let output = command
        .output()
        .context("run verify-live.sh without HOMELAB_ROOT")?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("unbound variable"),
        "verify-live.sh aborted on an unset variable:\n{stderr}"
    );
    Ok(())
}

#[test]
fn stubbed_run_writes_redacted_log_and_debrief() -> Result<()> {
    if !bash_available() || python_program().is_none() {
        return Ok(());
    }
    let temp = tempfile::TempDir::new()?;
    let (log, json) = run_live_fixture(temp.path())?;
    assert!(log.contains("Debrief Summary"), "missing debrief summary");
    assert!(log.contains("Overall verdict: PASS"));
    assert!(log.contains("[CMD]"));
    assert!(log.contains("[PASS]"));
    assert!(log.contains("L1-DOCTOR"));
    assert!(log.contains("L3-ADMIN-ACCESS"));
    assert!(log.contains("POSTGRES_PASSWORD=[REDACTED]"));
    assert!(log.contains("HTTP 302 to Cloudflare Access"));
    assert!(json.contains("\"verdict\": \"PASS\""));
    assert!(json.contains("\"id\": \"L1-DOCTOR\""));
    assert!(!log.contains(FIXTURE_SECRET), "secret leaked into the log");
    assert!(
        !json.contains(FIXTURE_SECRET),
        "secret leaked into the JSON debrief"
    );
    Ok(())
}

#[test]
fn live_env_check_rejects_stale_plaintext_and_wrong_mode() -> Result<()> {
    if !bash_available() || python_program().is_none() {
        return Ok(());
    }
    let stale_temp = tempfile::TempDir::new()?;
    let (status, output) = support::run_live_fixture_with_env(stale_temp.path(), |env_dir| {
        let stack_dir = env_dir.join("web_app");
        std::fs::create_dir_all(&stack_dir)?;
        let env_file = stack_dir.join("web_app.env");
        std::fs::write(&env_file, "JWT_SECRET=leftover\n")?;
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&env_file, std::fs::Permissions::from_mode(0o600))?;
        Ok(())
    })?;
    assert!(
        !status.success(),
        "a stale plaintext .env file must fail verification:\n{output}"
    );
    assert!(
        output.contains("[L1-ENV-web_app]") && output.contains("stale plaintext .env file"),
        "missing stale env failure:\n{output}"
    );
    assert!(
        !output.contains("JWT_SECRET=leftover"),
        "verification must not print secret file contents"
    );

    let mode_temp = tempfile::TempDir::new()?;
    let (status, output) = support::run_live_fixture_with_env(mode_temp.path(), |env_dir| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(env_dir, std::fs::Permissions::from_mode(0o755))?;
        Ok(())
    })?;
    assert!(
        !status.success(),
        "an env directory not in mode 0700 must fail verification:\n{output}"
    );
    assert!(
        output.contains("[L1-ENV-DIR]") && output.contains("expected 700"),
        "missing env directory mode failure:\n{output}"
    );
    Ok(())
}
