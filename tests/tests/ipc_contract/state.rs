//! Durable daemon state persistence, history cap, and corruption recovery.

use anyhow::Result;
use hl_ipc::{DaemonState, DeploymentRecord, MAX_DEPLOYMENTS_PER_STACK, TriggerSource};
use homelab_tests::TestEnv;

fn record(index: u64) -> DeploymentRecord {
    DeploymentRecord {
        image: format!("ghcr.io/example/web-app:{index}"),
        digest: format!("sha256:{index}"),
        timestamp: index,
        trigger: TriggerSource::Manual,
    }
}

#[test]
fn state_save_and_load_round_trip_writes_atomic_backup() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut state = DaemonState::default();
    state.mark_reconcile(10);
    state.mark_backup(20);
    state.mark_verify(30, 4);
    state.mark_update("web_app", 40);
    state.set_rollback_target("web_app", record(0));
    state.save(layout)?;

    let loaded = DaemonState::load(layout)?;
    assert_eq!(loaded, state);
    assert_eq!(loaded.last_reconcile, Some(10));
    assert_eq!(loaded.last_backup, Some(20));
    assert_eq!(loaded.last_verify, Some(30));
    assert_eq!(loaded.verified_snapshots, Some(4));
    assert_eq!(loaded.last_update("web_app"), Some(40));

    let backup = layout.state_path().with_extension("json.bak");
    assert!(layout.state_path().is_file());
    assert!(backup.is_file(), "save must persist the backup copy");
    assert_eq!(
        std::fs::read_to_string(layout.state_path())?,
        std::fs::read_to_string(&backup)?
    );
    let temporary = layout.runtime_dir().join("state.json.tmp");
    assert!(
        !temporary.exists(),
        "atomic write must rename its temp file"
    );

    let mut loaded = loaded;
    assert_eq!(loaded.take_rollback_target("web_app"), Some(record(0)));
    assert_eq!(loaded.take_rollback_target("web_app"), None);
    Ok(())
}

#[test]
fn deployment_history_keeps_only_newest_records() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut state = DaemonState::default();
    let total = MAX_DEPLOYMENTS_PER_STACK as u64 + 3;
    for index in 0..total {
        state.save_deployment(layout, "web_app", record(index))?;
    }

    let loaded = DaemonState::load(layout)?;
    let history = loaded.history("web_app");
    assert_eq!(history.len(), MAX_DEPLOYMENTS_PER_STACK);
    assert_eq!(history.first().map(|record| record.timestamp), Some(3));
    assert_eq!(
        history.last().map(|record| record.timestamp),
        Some(total - 1)
    );
    let previous_digest = format!("sha256:{}", total - 2);
    assert_eq!(
        loaded.previous_digest("web_app"),
        Some(previous_digest.as_str())
    );
    assert_eq!(
        loaded
            .previous_record("web_app")
            .map(|record| record.timestamp),
        Some(total - 2)
    );
    assert_eq!(
        loaded.current("web_app").map(|record| record.timestamp),
        Some(total - 1)
    );
    Ok(())
}

#[test]
fn corrupt_state_is_quarantined_and_backup_state_is_recovered() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut state = DaemonState::default();
    state.save_deployment(layout, "web_app", record(1))?;
    std::fs::write(layout.state_path(), b"{ corrupt state")?;

    let recovered = DaemonState::load(layout)?;
    assert_eq!(recovered.current("web_app"), Some(&record(1)));
    assert!(!layout.state_path().is_file());
    assert!(has_quarantined_state(layout)?);
    Ok(())
}

#[test]
fn corrupt_state_with_unusable_backup_starts_empty() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut state = DaemonState::default();
    state.save_deployment(layout, "web_app", record(1))?;
    let backup = layout.state_path().with_extension("json.bak");
    std::fs::write(layout.state_path(), b"broken primary")?;
    std::fs::write(&backup, b"broken backup")?;

    let recovered = DaemonState::load(layout)?;
    assert_eq!(recovered, DaemonState::default());
    assert!(has_quarantined_state(layout)?);
    Ok(())
}

fn has_quarantined_state(layout: &hl_core::PathLayout) -> Result<bool> {
    let entries = std::fs::read_dir(layout.runtime_dir())?.collect::<std::io::Result<Vec<_>>>()?;
    Ok(entries.iter().any(|entry| {
        entry
            .file_name()
            .to_string_lossy()
            .starts_with("state.json.corrupt.")
    }))
}
