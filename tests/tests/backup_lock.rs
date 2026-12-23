//! Cross-process backup lock recovery and file ownership checks.

use std::time::Duration;

use anyhow::{Result, bail};
use hl_backup::acquire_backup_lock;
use homelab_tests::TestEnv;

#[test]
fn backup_lock_recovers_empty_or_corrupt_lockfile_and_removes_it_on_drop() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let path = layout.runtime_dir().join("backup.lock");
    std::fs::create_dir_all(layout.runtime_dir())?;

    for stale in ["", "999999\nnot a pid\n", "\0\0\0"] {
        std::fs::write(&path, stale)?;
        let guard = acquire_backup_lock(layout, Duration::from_secs(1))?;
        let owned = std::fs::read_to_string(&path)?;
        assert_eq!(owned.trim(), std::process::id().to_string());
        drop(guard);
        assert!(
            !path.exists(),
            "dropping the guard must unlink the lockfile"
        );
    }
    Ok(())
}

#[test]
fn waiting_backup_lock_does_not_unlink_live_holder() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let path = layout.runtime_dir().join("backup.lock");
    let holder = acquire_backup_lock(layout, Duration::from_secs(1))?;
    let contended = acquire_backup_lock(layout, Duration::from_millis(20));
    match contended {
        Err(hl_backup::BackupError::BackupBusy { path: busy_path }) => {
            assert_eq!(busy_path, path);
        }
        other => bail!("expected BackupBusy, got {other:?}"),
    }
    assert!(
        path.is_file(),
        "a waiting run must not unlink the live lockfile"
    );
    let holder_text = std::fs::read_to_string(&path)?;
    assert_eq!(holder_text.trim(), std::process::id().to_string());
    drop(holder);
    assert!(!path.exists());
    Ok(())
}
