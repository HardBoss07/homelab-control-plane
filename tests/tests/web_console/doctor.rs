//! Doctor endpoint checks for symlinked identity and secrets paths.

use std::process::Command;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use hl_cli::commands::doctor::checks::{CheckStatus, check_root, check_vault};
use hl_core::homelab_uid_gid;
use hl_secrets::VaultIdentity;
use homelab_tests::TestEnv;
use serde_json::Value;

use super::common::{ImageDeployer, app, call, context, request};

/// Finds the named check in a doctor response body.
fn named_check<'a>(body: &'a Value, name: &str) -> Result<&'a Value> {
    let checks = body["checks"].as_array().context("checks array missing")?;
    checks
        .iter()
        .find(|check| check["name"] == name)
        .with_context(|| format!("check '{name}' missing from doctor report"))
}

/// Asserts a check failed and named the symlink substitution in its detail.
fn assert_symlink_failure(check: &Value, expected_name: &str) -> Result<()> {
    assert_eq!(check["name"], expected_name);
    assert_eq!(
        check["status"], "fail",
        "a symlinked path must never pass the doctor check"
    );
    assert!(
        check["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("symlink")),
        "the detail must name the symlink substitution"
    );
    Ok(())
}

#[tokio::test]
async fn doctor_rejects_symlinked_identity_file() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    // Store the real key outside the secrets directory, then link it in.
    let outside = layout.root().join("outside-identity.key");
    std::fs::write(&outside, identity.secret_key().as_str())?;
    let identity_path = layout.secrets_dir().join("identity.key");
    std::os::unix::fs::symlink(&outside, &identity_path)?;

    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, body) = call(
        &app,
        request("GET", "/api/doctor", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_symlink_failure(named_check(&body, "identity key")?, "identity key")
}

#[tokio::test]
async fn doctor_rejects_non_regular_identity_path() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity_path = layout.secrets_dir().join("identity.key");
    std::fs::create_dir_all(&identity_path)?;

    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, body) = call(
        &app,
        request("GET", "/api/doctor", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let check = named_check(&body, "identity key")?;
    assert_eq!(check["status"], "fail");
    assert!(
        check["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("not a regular file")),
        "non-regular identity path must be reported clearly: {check}"
    );
    Ok(())
}

#[tokio::test]
async fn doctor_rejects_symlinked_secrets_dir() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    // Replace the real secrets directory with a symlink to a directory elsewhere.
    let outside = layout.root().join("outside-secrets");
    std::fs::rename(layout.secrets_dir(), &outside)?;
    std::os::unix::fs::symlink(&outside, layout.secrets_dir())?;

    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, body) = call(
        &app,
        request("GET", "/api/doctor", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_symlink_failure(named_check(&body, "root layout")?, "root layout")
}

#[tokio::test]
async fn doctor_accepts_a_strict_mode_identity_on_disk() -> Result<()> {
    let env = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(env.layout(), &identity)?;

    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, body) = call(
        &app,
        request("GET", "/api/doctor", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let check = named_check(&body, "identity key")?;
    assert_eq!(
        check["status"], "pass",
        "a 0600 on-disk key must pass: {check}"
    );
    Ok(())
}

#[tokio::test]
async fn doctor_rejects_a_world_readable_identity() -> Result<()> {
    let env = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(env.layout(), &identity)?;
    use std::os::unix::fs::PermissionsExt;
    let path = env.layout().secrets_dir().join("identity.key");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))?;

    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, body) = call(
        &app,
        request("GET", "/api/doctor", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let check = named_check(&body, "identity key")?;
    assert_eq!(check["status"], "fail");
    assert!(
        check["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("0644")),
        "the world-readable mode must be named: {check}"
    );
    Ok(())
}

#[tokio::test]
async fn doctor_accepts_systemd_credential_modes() -> Result<()> {
    match std::env::var("HL_TEST_CREDENTIAL_MODE").as_deref() {
        Ok(mode) => {
            // Child branch: the parent prepared the credential directory
            // and pointed CREDENTIALS_DIRECTORY at it.
            let env = TestEnv::new()?;
            let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
            let (_status, body) = call(
                &app,
                request("GET", "/api/doctor", Some("test-token"), None)?,
            )
            .await?;
            let check = named_check(&body, "identity key")?;
            assert_eq!(
                check["status"], "pass",
                "credential mode {mode} must not trip the doctor check: {check}"
            );
            Ok(())
        }
        Err(_) => {
            // Parent branch: std::env::set_var is unsafe in edition 2024,
            // so the credential environment is delivered by re-exec.
            let executable = std::env::current_exe()?;
            use std::os::unix::fs::PermissionsExt;
            for mode in ["0400", "0440"] {
                let dir = tempfile::TempDir::new()?;
                let credential = dir.path().join("age-identity");
                std::fs::write(&credential, b"AGE-SECRET-KEY-1placeholder")?;
                std::fs::set_permissions(
                    &credential,
                    std::fs::Permissions::from_mode(u32::from_str_radix(mode, 8)?),
                )?;
                let output = Command::new(&executable)
                    .args(["--exact", "doctor::doctor_accepts_systemd_credential_modes"])
                    .env("HL_TEST_CREDENTIAL_MODE", mode)
                    .env("CREDENTIALS_DIRECTORY", dir.path())
                    .output()?;
                assert!(
                    output.status.success(),
                    "child mode {mode} failed: stdout={} stderr={}",
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            Ok(())
        }
    }
}

#[tokio::test]
async fn doctor_reports_the_homelab_service_account() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, body) = call(
        &app,
        request("GET", "/api/doctor", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let check = named_check(&body, "homelab service account")?;
    let detail = check["detail"]
        .as_str()
        .context("service account detail missing")?;
    // The host may or may not carry the account, so the verdict is
    // cross-checked against the public resolver instead of assumed.
    match homelab_uid_gid() {
        Ok((uid, gid)) => {
            assert_eq!(
                check["status"], "pass",
                "a resolvable account must pass: {check}"
            );
            assert!(
                detail.contains(&format!("uid {uid}, gid {gid}")),
                "the pass detail must report the resolved ids: {check}"
            );
        }
        Err(error) => {
            assert_eq!(
                check["status"], "fail",
                "a missing account must fail: {check}"
            );
            assert_eq!(
                detail,
                error.to_string(),
                "the fail detail must surface the resolver error: {check}"
            );
            assert!(
                detail.contains("useradd"),
                "the fail detail must carry the remediation hint: {check}"
            );
        }
    }
    Ok(())
}

/// Seeds the healthy vault fixture both doctor surfaces share: a saved
/// `0600` identity plus a vault holding two admin credentials.
fn seed_vault_fixture(env: &TestEnv) -> Result<()> {
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(env.layout(), &identity)?;
    let mut data = hl_secrets::VaultData::new();
    data.set_admin("CF_API_TOKEN", "token");
    data.set_admin("CF_ACCOUNT_ID", "account");
    hl_secrets::save_vault(env.layout(), &identity, &data)?;
    Ok(())
}

#[tokio::test]
async fn doctor_vault_checks_agree_on_an_identical_fixture() -> Result<()> {
    let env = TestEnv::new()?;
    seed_vault_fixture(&env)?;

    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, body) = call(
        &app,
        request("GET", "/api/doctor", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let web_detail = named_check(&body, "vault decryption")?["detail"]
        .as_str()
        .context("vault decryption detail missing")?
        .to_owned();

    let cli_check = check_vault(env.layout());
    assert_eq!(cli_check.status, CheckStatus::Pass);
    assert_eq!(cli_check.detail, web_detail);
    assert_eq!(web_detail, "decrypted (2 admin keys)");
    Ok(())
}

#[tokio::test]
async fn doctor_surfaces_reject_the_same_symlinked_secrets_dir() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    // Replace the real secrets directory with a symlink to a directory elsewhere.
    let outside = layout.root().join("outside-secrets");
    std::fs::rename(layout.secrets_dir(), &outside)?;
    std::os::unix::fs::symlink(&outside, layout.secrets_dir())?;

    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, body) = call(
        &app,
        request("GET", "/api/doctor", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_symlink_failure(named_check(&body, "root layout")?, "root layout")?;

    let cli_check = check_root(layout);
    assert_eq!(cli_check.status, CheckStatus::Fail);
    assert!(
        cli_check.detail.contains("symlink"),
        "the CLI surface must reject the same symlink: {}",
        cli_check.detail
    );
    Ok(())
}
