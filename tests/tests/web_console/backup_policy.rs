//! WEB-10: backup policy validation and TOTP gating for the console backup
//! endpoint. The manifest backup policy is checked before the TOTP gate so
//! invalid requests cannot burn verification windows. Concurrent backup
//! serialization lives in backup_serialization.rs and reuses the shared
//! runner and setup helpers below.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Context, Result};
use axum::Router;
use axum::http::StatusCode;
use hl_backup::{BackupCredentials, BackupResult, CommandOutput, CommandRunner, CommandSpec};
use hl_core::{BackupConfig, Manifest};
use hl_secrets::{TotpSeed, VaultIdentity};
use homelab_d::clock::now_unix;
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{ImageDeployer, app, call, manifest, request};

/// Returns the shared manifest with a backup policy section attached.
pub(super) fn manifest_with_backup(enabled: bool) -> Manifest {
    let mut manifest = manifest();
    manifest.backup = Some(BackupConfig {
        enabled,
        repository_key: "RESTIC_REPOSITORY".to_owned(),
        password_key: "RESTIC_PASSWORD".to_owned(),
        schedule: "0 3 * * *".to_owned(),
        keep_daily: 7,
        keep_weekly: 4,
        keep_monthly: 2,
    });
    manifest
}

/// Records every Restic command and reports the highest concurrency observed.
#[derive(Debug, Default)]
pub(super) struct BackupRunner {
    active: AtomicUsize,
    pub(super) max_active: AtomicUsize,
    pub(super) runs: AtomicUsize,
}

impl CommandRunner for BackupRunner {
    fn run(&self, command: &CommandSpec) -> BackupResult<CommandOutput> {
        let active = self.active.fetch_add(1, Ordering::SeqCst);
        self.max_active.fetch_max(active + 1, Ordering::SeqCst);
        // Hold each command open long enough that an unserialized backup
        // would overlap a second concurrent run.
        std::thread::sleep(Duration::from_millis(60));
        let output = match command.args.first().map(String::as_str) {
            Some("snapshots") => Ok(CommandOutput::success(
                br#"[{"id":"abc","short_id":"abc","time":"2026-12-01T00:00:00Z","tags":[]}]"#
                    .to_vec(),
            )),
            _ => Ok(CommandOutput::success(Vec::new())),
        };
        self.active.fetch_sub(1, Ordering::SeqCst);
        self.runs.fetch_add(1, Ordering::SeqCst);
        output
    }
}

/// Saves the identity, stores a TOTP seed, persists the manifest, and builds
/// the console router with injected backup credentials and the fake runner.
pub(super) fn setup(
    env: &TestEnv,
    manifest: Manifest,
    runner: Arc<BackupRunner>,
) -> Result<(Router, TotpSeed)> {
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    let seed = TotpSeed::generate();
    hl_secrets::store_totp(layout, &identity, &seed)?;
    std::fs::write(layout.manifest_path(), manifest.to_toml_string()?)?;
    let context = homelab_d::DaemonContext::new(
        layout.clone(),
        manifest,
        Arc::new(ImageDeployer::default()),
    )?
    .with_backup(
        BackupCredentials::new("file:///tmp/repo", "pw")?,
        Duration::ZERO,
    )
    .with_backup_runner(runner);
    Ok((app(context), seed))
}

/// A valid TOTP code for the test manifest's node name.
pub(super) fn code(seed: &TotpSeed, at: u64) -> Result<String> {
    Ok(seed.generate_code(&manifest().node.name, "admin", at)?)
}

#[tokio::test]
async fn backup_policy_missing_returns_conflict_before_totp() -> Result<()> {
    let env = TestEnv::new()?;
    let runner = Arc::new(BackupRunner::default());
    let (app, seed) = setup(&env, manifest(), runner.clone())?;

    // No TOTP at all still conflicts on the policy, proving the policy gate
    // runs before the TOTP window is touched.
    let (status, body) = call(
        &app,
        request("POST", "/api/backup", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "backup_not_configured");

    // A valid code must not turn the missing policy into a backup run.
    let req = request(
        "POST",
        "/api/backup",
        Some("test-token"),
        Some(json!({ "totp": code(&seed, now_unix())? })),
    )?;
    let (status, body) = call(&app, req).await?;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "backup_not_configured");
    assert_eq!(runner.runs.load(Ordering::SeqCst), 0);
    Ok(())
}

#[tokio::test]
async fn backup_policy_disabled_returns_conflict() -> Result<()> {
    let env = TestEnv::new()?;
    let runner = Arc::new(BackupRunner::default());
    let (app, seed) = setup(&env, manifest_with_backup(false), runner.clone())?;

    let req = request(
        "POST",
        "/api/backup",
        Some("test-token"),
        Some(json!({ "totp": code(&seed, now_unix())? })),
    )?;
    let (status, body) = call(&app, req).await?;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "backup_disabled");
    assert_eq!(
        body["error"].as_str(),
        Some("backups are disabled in homelab.toml"),
        "the message must mirror the hl-cli backup wording"
    );
    assert_eq!(runner.runs.load(Ordering::SeqCst), 0);
    Ok(())
}

#[tokio::test]
async fn backup_missing_totp_returns_validation_error() -> Result<()> {
    let env = TestEnv::new()?;
    let runner = Arc::new(BackupRunner::default());
    let (app, _seed) = setup(&env, manifest_with_backup(true), runner.clone())?;

    for body in [None, Some(json!({})), Some(json!({ "totp": "  " }))] {
        let (status, value) = call(
            &app,
            request("POST", "/api/backup", Some("test-token"), body)?,
        )
        .await?;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(value["code"], "validation_failed");
        assert_eq!(value["field"], "totp");
    }
    assert_eq!(runner.runs.load(Ordering::SeqCst), 0);
    Ok(())
}

#[tokio::test]
async fn backup_invalid_totp_returns_forbidden() -> Result<()> {
    let env = TestEnv::new()?;
    let runner = Arc::new(BackupRunner::default());
    let (app, _seed) = setup(&env, manifest_with_backup(true), runner.clone())?;

    let req = request(
        "POST",
        "/api/backup",
        Some("test-token"),
        Some(json!({ "totp": "000000" })),
    )?;
    let (status, _body) = call(&app, req).await?;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(runner.runs.load(Ordering::SeqCst), 0);
    Ok(())
}

/// The wizard TOTP rejection must answer 400 with the stable `invalid_totp`
/// code, while any other wizard validation failure stays on the generic
/// `invalid_request` code.
#[tokio::test]
async fn wizard_validation_totp_maps_to_invalid_totp_code() -> Result<()> {
    let totp = homelab_d::web::test_wizard_error_response(hl_wizard::WizardError::Validation(
        "TOTP verification failed: invalid TOTP code: code does not match".to_owned(),
    ));
    assert_eq!(totp.status(), StatusCode::BAD_REQUEST);
    let bytes = axum::body::to_bytes(totp.into_body(), 1 << 20).await?;
    let body: serde_json::Value = serde_json::from_slice(&bytes)?;
    assert_eq!(body["code"], "invalid_totp");

    let generic = homelab_d::web::test_wizard_error_response(hl_wizard::WizardError::Validation(
        "stack name must be lowercase".to_owned(),
    ));
    assert_eq!(generic.status(), StatusCode::BAD_REQUEST);
    let bytes = axum::body::to_bytes(generic.into_body(), 1 << 20).await?;
    let body: serde_json::Value = serde_json::from_slice(&bytes)?;
    assert_eq!(body["code"], "invalid_request");
    Ok(())
}

#[tokio::test]
async fn backup_with_valid_totp_runs_backup_and_journals_actor() -> Result<()> {
    let env = TestEnv::new()?;
    let runner = Arc::new(BackupRunner::default());
    let (app, seed) = setup(&env, manifest_with_backup(true), runner.clone())?;

    let mut builder = request(
        "POST",
        "/api/backup",
        Some("test-token"),
        Some(json!({ "totp": code(&seed, now_unix())? })),
    )?;
    builder
        .headers_mut()
        .insert("x-homelab-actor", "alice".parse()?);
    let (status, body) = call(&app, builder).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["backup"], true);
    assert_eq!(body["staging_purged"], true);
    assert_eq!(body["pruned"], true);
    assert_eq!(body["actor"], "alice");

    let journal = homelab_d::AuditLogger::for_layout(env.layout()).read_all()?;
    let event = journal
        .iter()
        .find(|event| event.kind == homelab_d::AuditKind::Backup)
        .context("backup journal entry missing")?;
    assert_eq!(event.actor.as_deref(), Some("alice"));
    Ok(())
}
