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
