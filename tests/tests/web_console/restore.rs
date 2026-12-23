use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use hl_backup::{BackupCredentials, BackupResult, CommandOutput, CommandRunner, CommandSpec};
use hl_secrets::{TotpSeed, VaultIdentity};
use homelab_d::clock::now_unix;
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{ImageDeployer, app, call, context, manifest, request};

#[derive(Debug, Default)]
struct RestoreRunner {
    commands: Mutex<Vec<CommandSpec>>,
}

impl CommandRunner for RestoreRunner {
    fn run(&self, command: &CommandSpec) -> BackupResult<CommandOutput> {
        if let Ok(mut commands) = self.commands.lock() {
            commands.push(command.clone());
        }
        match command.args.first().map(String::as_str) {
            Some("snapshots") => Ok(CommandOutput::success(
                br#"[{"id":"abc","short_id":"abc","time":"2026-12-01T00:00:00Z","tags":[]}]"#
                    .to_vec(),
            )),
            _ => Ok(CommandOutput::success(Vec::new())),
        }
    }
}

fn setup(env: &TestEnv) -> Result<(Arc<ImageDeployer>, Arc<RestoreRunner>, TotpSeed)> {
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    let seed = TotpSeed::generate();
    hl_secrets::store_totp(layout, &identity, &seed)?;
    std::fs::write(layout.manifest_path(), manifest().to_toml_string()?)?;
    Ok((
        Arc::new(ImageDeployer::default()),
        Arc::new(RestoreRunner::default()),
        seed,
    ))
}

#[tokio::test]
async fn snapshot_listing_returns_restic_entries() -> Result<()> {
    let env = TestEnv::new()?;
    let (deployer, runner, _seed) = setup(&env)?;
    let context = context(&env, deployer)?
        .with_backup(
            BackupCredentials::new("file:///tmp/repo", "pw")?,
            Duration::ZERO,
        )
        .with_backup_runner(runner);
    let app = app(context);

    let (status, body) = call(
        &app,
        request("GET", "/api/snapshots/web_app", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["snapshots"][0]["id"], "abc");
    Ok(())
}

#[tokio::test]
async fn restore_requires_totp_takes_safety_snapshot_and_journals() -> Result<()> {
    let env = TestEnv::new()?;
    let (deployer, runner, seed) = setup(&env)?;
    let context = context(&env, deployer.clone())?
        .with_backup(
            BackupCredentials::new("file:///tmp/repo", "pw")?,
            Duration::ZERO,
        )
        .with_backup_runner(runner.clone());
    let app = app(context);

    let (status, _) = call(
        &app,
        request(
            "POST",
            "/api/restore/web_app",
            Some("test-token"),
            Some(json!({ "code": "000000" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(deployer.stops.lock().is_ok_and(|stops| stops.is_empty()));

    let code = seed.generate_code(&manifest().node.name, "admin", now_unix())?;
    let mut builder = request(
        "POST",
        "/api/restore/web_app",
        Some("test-token"),
        Some(json!({ "code": code, "snapshot": "abc" })),
    )?;
    builder
        .headers_mut()
        .insert("x-homelab-actor", "alice".parse()?);
    let (status, body) = call(&app, builder).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["restored"], true);
    assert_eq!(body["snapshot"], "abc");
    assert_eq!(body["safety_snapshot"], "homelab-safety:web_app");
    assert_eq!(
        deployer.stops.lock().ok().map(|stops| stops.clone()),
        Some(vec!["web_app".to_owned()]),
        "the stack must stop before its data is restored"
    );

    let commands = runner
        .commands
        .lock()
        .map_err(|_| anyhow::anyhow!("command log lock was poisoned"))?;
    let backup = commands
        .iter()
        .find(|command| command.args.first().map(String::as_str) == Some("backup"))
        .context("pre-restore safety snapshot was not taken")?;
    assert!(backup.args.iter().any(|arg| arg == "homelab-safety"));
    let restore = commands
        .iter()
        .find(|command| command.args.first().map(String::as_str) == Some("restore"))
        .context("restic restore was not invoked")?;
    assert!(restore.args.iter().any(|arg| arg == "--include"));
    drop(commands);

    let journal = homelab_d::AuditLogger::for_layout(env.layout()).read_all()?;
    let event = journal
        .iter()
        .find(|event| event.kind == homelab_d::AuditKind::Restore)
        .context("restore journal entry missing")?;
    assert_eq!(event.actor.as_deref(), Some("alice"));
    Ok(())
}

#[tokio::test]
async fn restore_actor_header_strips_controls_and_caps_length() -> Result<()> {
    let env = TestEnv::new()?;
    let (deployer, runner, seed) = setup(&env)?;
    let context = context(&env, deployer.clone())?
        .with_backup(
            BackupCredentials::new("file:///tmp/repo", "pw")?,
            Duration::ZERO,
        )
        .with_backup_runner(runner.clone());
    let app = app(context);

    let code = seed.generate_code(&manifest().node.name, "admin", now_unix())?;
    let mut builder = request(
        "POST",
        "/api/restore/web_app",
        Some("test-token"),
        Some(json!({ "code": code, "snapshot": "abc" })),
    )?;
    // A tab is a control character and the suffix exceeds the 64 char cap.
    let raw = format!("ali\tce{}", "b".repeat(80));
    builder
        .headers_mut()
        .insert("x-homelab-actor", raw.parse()?);
    let (status, body) = call(&app, builder).await?;
    assert_eq!(status, StatusCode::OK);

    let actor = body["actor"]
        .as_str()
        .context("actor missing from response")?;
    assert_eq!(actor, format!("alice{}", "b".repeat(59)));
    assert_eq!(actor.chars().count(), 64);
    assert!(
        !actor.chars().any(|character| character.is_control()),
        "control characters must be stripped from the actor"
    );

    let journal = homelab_d::AuditLogger::for_layout(env.layout()).read_all()?;
    let event = journal
        .iter()
        .find(|event| event.kind == homelab_d::AuditKind::Restore)
        .context("restore journal entry missing")?;
    assert_eq!(event.actor.as_deref(), Some(actor));
    Ok(())
}
