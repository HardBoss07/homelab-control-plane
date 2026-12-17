//! Host OS update visibility reads from standard system paths.

use std::fs;
use std::path::Path;

use anyhow::Result;
use hl_ipc::{OsUpdateStatus, REBOOT_REQUIRED_PATH, UPDATES_AVAILABLE_PATH, read_os_update_status};
use tempfile::TempDir;

fn write_marker(root: &Path, absolute_path: &str, contents: &str) -> Result<()> {
    let path = root.join(absolute_path.trim_start_matches('/'));
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, contents)?;
    Ok(())
}

#[test]
fn missing_host_markers_report_no_updates_and_no_reboot() -> Result<()> {
    let root = TempDir::new()?;
    assert_eq!(
        read_os_update_status(root.path()),
        OsUpdateStatus {
            reboot_required: false,
            pending_updates: None,
            security_updates: None,
        }
    );
    Ok(())
}

#[test]
fn reboot_required_marker_sets_reboot_flag() -> Result<()> {
    let root = TempDir::new()?;
    write_marker(root.path(), REBOOT_REQUIRED_PATH, "")?;
    let status = read_os_update_status(root.path());
    assert!(status.reboot_required);
    assert_eq!(status.pending_updates, None);
    assert_eq!(status.security_updates, None);
    Ok(())
}

#[test]
fn updates_available_pending_only_populates_pending_count() -> Result<()> {
    let root = TempDir::new()?;
    write_marker(
        root.path(),
        UPDATES_AVAILABLE_PATH,
        "5 updates can be applied immediately.\n",
    )?;
    let status = read_os_update_status(root.path());
    assert!(!status.reboot_required);
    assert_eq!(status.pending_updates, Some(5));
    assert_eq!(status.security_updates, None);
    Ok(())
}

#[test]
fn updates_available_pending_and_security_populates_both_counts() -> Result<()> {
    let root = TempDir::new()?;
    write_marker(
        root.path(),
        UPDATES_AVAILABLE_PATH,
        "7 updates can be applied immediately.\n3 of these updates are standard security updates.\n",
    )?;
    let status = read_os_update_status(root.path());
    assert_eq!(status.pending_updates, Some(7));
    assert_eq!(status.security_updates, Some(3));
    Ok(())
}
