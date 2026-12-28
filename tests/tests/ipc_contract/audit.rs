//! Append-only audit journal, chronological reads, and size-cap rotation.

use std::os::unix::fs::PermissionsExt;

use anyhow::Result;
use hl_ipc::{AuditEvent, AuditKind, AuditLogger};
use homelab_tests::TestEnv;

fn event(timestamp: u64, kind: AuditKind, detail: &str) -> AuditEvent {
    AuditEvent {
        timestamp,
        kind,
        stack: Some("web_app".to_owned()),
        actor: Some("hl-cli".to_owned()),
        detail: detail.to_owned(),
    }
}

fn mode(path: &std::path::Path) -> Result<u32> {
    Ok(std::fs::metadata(path)?.permissions().mode() & 0o777)
}

#[test]
fn audit_append_creates_private_journal_directory_and_file() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let logs = layout.logs_dir();
    if logs.exists() {
        std::fs::remove_dir_all(&logs)?;
    }
    let logger = AuditLogger::for_layout(layout);
    logger.append(&event(10, AuditKind::Auth, "login succeeded"))?;
    assert_eq!(mode(&logs)?, 0o700, "journal directory must be 0700");
    assert_eq!(mode(logger.path())?, 0o600, "journal file must be 0600");

    std::fs::set_permissions(&logs, std::fs::Permissions::from_mode(0o755))?;
    std::fs::set_permissions(logger.path(), std::fs::Permissions::from_mode(0o644))?;
    logger.append(&event(20, AuditKind::Apply, "apply started"))?;
    assert_eq!(mode(&logs)?, 0o700, "append must tighten the directory");
    assert_eq!(mode(logger.path())?, 0o600, "append must tighten the file");
    assert_eq!(logger.read_all()?.len(), 2);
    Ok(())
}

#[test]
fn audit_read_all_is_empty_before_any_append() -> Result<()> {
    let env = TestEnv::new()?;
    let logger = AuditLogger::for_layout(env.layout());
    assert!(logger.read_all()?.is_empty());
    assert_eq!(logger.path(), env.layout().journal_path());
    Ok(())
}

#[test]
fn audit_append_and_read_all_are_chronological_across_rotation() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let first = event(10, AuditKind::Backup, &"x".repeat(256));
    let first_line = serde_json::to_string(&first)?;
    let cap = first_line.len() as u64 + 1;
    let logger = AuditLogger::for_layout(layout).with_max_bytes(cap);

    logger.append(&first)?;
    assert!(!logger.archive_path().exists());
    logger.append(&event(20, AuditKind::Reconcile, "second"))?;
    assert!(logger.archive_path().is_file());
    assert_eq!(std::fs::metadata(logger.archive_path())?.len(), cap);
    logger.append(&event(30, AuditKind::ImageUpdate, "third"))?;
    assert_eq!(std::fs::metadata(logger.archive_path())?.len(), cap);

    let events = logger.read_all()?;
    assert_eq!(
        events
            .iter()
            .map(|event| event.timestamp)
            .collect::<Vec<_>>(),
        vec![10, 20, 30]
    );
    assert_eq!(events[0].kind, AuditKind::Backup);
    assert_eq!(events[1].kind, AuditKind::Reconcile);
    assert_eq!(events[2].kind, AuditKind::ImageUpdate);

    let archive_name = logger.archive_path();
    let archive_file = archive_name
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
    assert_eq!(archive_file, "events.jsonl.1");
    let archive = std::fs::read_to_string(logger.archive_path())?;
    assert!(archive.contains("\"timestamp\":10"));
    assert!(archive.contains("\"kind\":\"backup\""));
    let current = std::fs::read_to_string(logger.path())?;
    assert!(!current.contains("\"timestamp\":10"));
    assert!(current.contains("\"timestamp\":20"));
    assert!(current.contains("\"timestamp\":30"));
    Ok(())
}

#[test]
fn second_rotation_drops_oldest_events_and_keeps_chronological_order() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let first = event(10, AuditKind::Backup, &"x".repeat(256));
    let cap = serde_json::to_string(&first)?.len() as u64 * 2 + 1;
    let logger = AuditLogger::for_layout(layout).with_max_bytes(cap);

    for (timestamp, kind) in [
        (10, AuditKind::Backup),
        (20, AuditKind::Reconcile),
        (30, AuditKind::ImageUpdate),
        (40, AuditKind::DriftRepair),
        (50, AuditKind::Rollback),
    ] {
        logger.append(&event(timestamp, kind, &"x".repeat(256)))?;
    }

    let archive = std::fs::read_to_string(logger.archive_path())?;
    assert!(!archive.contains("\"timestamp\":10"));
    assert!(!archive.contains("\"timestamp\":20"));
    assert!(archive.contains("\"timestamp\":30"));
    assert!(archive.contains("\"timestamp\":40"));
    let current = std::fs::read_to_string(logger.path())?;
    assert!(!current.contains("\"timestamp\":30"));
    assert!(current.contains("\"timestamp\":50"));

    let timestamps: Vec<u64> = logger
        .read_all()?
        .iter()
        .map(|event| event.timestamp)
        .collect();
    assert_eq!(timestamps, vec![30, 40, 50]);
    Ok(())
}
