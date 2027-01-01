//! F-21: audit coverage for wizard commits and failed operator backups.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use hl_backup::{
    BackupCredentials, BackupError, BackupResult, CommandOutput, CommandRunner, CommandSpec,
};
use hl_secrets::{TotpSeed, VaultIdentity};
use homelab_d::clock::now_unix;
use homelab_tests::TestEnv;
use serde_json::json;

use super::backup_policy::{code, manifest_with_backup};
use super::common::{ImageDeployer, app, call, context, manifest, request, web_state};
use super::wizard_commit::complete_add_session;

#[derive(Debug, Default)]
struct FailingRunner;

impl CommandRunner for FailingRunner {
    fn run(&self, command: &CommandSpec) -> BackupResult<CommandOutput> {
        Err(BackupError::CommandFailed {
            stack: "<all>".to_owned(),
            program: command.program.clone(),
            detail: "secret-token-ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789".to_owned(),
        })
    }
}

#[tokio::test]
async fn wizard_commit_appends_audit_event_with_actor_and_stack() -> Result<()> {
    let env = TestEnv::new()?;
    std::fs::write(env.layout().manifest_path(), manifest().to_toml_string()?)?;
    hl_cli::identity::save_identity(env.layout(), &VaultIdentity::generate())?;
    complete_add_session(&env, "audit-commit-01", "audited_app")?;
    let state = web_state(context(&env, Arc::new(ImageDeployer::default()))?);
    let app = homelab_d::web_router(state);

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/wizard/resume",
            Some("test-token"),
            Some(json!({ "id": "audit-commit-01" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "{body}");

    let mut builder = request(
        "POST",
        "/api/wizard/audit-commit-01/commit",
        Some("test-token"),
        None,
    )?;
    builder
        .headers_mut()
        .insert("x-homelab-actor", "alice".parse()?);
    let (status, body) = call(&app, builder).await?;
    assert_eq!(status, StatusCode::OK, "{body}");

    let journal = homelab_d::AuditLogger::for_layout(env.layout()).read_all()?;
    let event = journal
        .iter()
        .find(|event| event.kind == homelab_d::AuditKind::WizardCommit)
        .context("wizard commit audit event missing")?;
    assert_eq!(event.actor.as_deref(), Some("alice"));
    assert_eq!(event.stack.as_deref(), Some("audited_app"));
    assert!(event.detail.contains("audit-commit-01"));
    Ok(())
}

#[tokio::test]
async fn failed_operator_backup_appends_redacted_audit_event() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    let seed = TotpSeed::generate();
    hl_secrets::store_totp(layout, &identity, &seed)?;
    let manifest = manifest_with_backup(true);
    std::fs::write(layout.manifest_path(), manifest.to_toml_string()?)?;
    let daemon_context = homelab_d::DaemonContext::new(
        layout.clone(),
        manifest,
        Arc::new(ImageDeployer::default()),
    )?
    .with_backup(
        BackupCredentials::new("file:///tmp/repo", "pw")?,
        Duration::ZERO,
    )
    .with_backup_runner(Arc::new(FailingRunner));
    let app = app(daemon_context);

    let mut builder = request(
        "POST",
        "/api/backup",
        Some("test-token"),
        Some(json!({ "totp": code(&seed, now_unix())? })),
    )?;
    builder
        .headers_mut()
        .insert("x-homelab-actor", "bob".parse()?);
    let (status, _body) = call(&app, builder).await?;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);

    let journal = homelab_d::AuditLogger::for_layout(layout).read_all()?;
    let event = journal
        .iter()
        .find(|event| event.kind == homelab_d::AuditKind::Backup)
        .context("failed backup audit event missing")?;
    assert_eq!(event.actor.as_deref(), Some("bob"));
    assert!(event.detail.contains("operator backup failed"));
    assert!(
        !event
            .detail
            .contains("ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789")
    );
    Ok(())
}
