//! Host OS update parsing from unprivileged system files.

use anyhow::Result;
use homelab_d::health::{OsUpdateStatus, read_os_update_status};
use tempfile::TempDir;

#[test]
fn reports_reboot_and_pending_security_updates() -> Result<()> {
    let root = TempDir::new()?;
    assert_eq!(
        read_os_update_status(root.path()),
        OsUpdateStatus::default()
    );

    std::fs::create_dir_all(root.path().join("var/run"))?;
    std::fs::write(root.path().join("var/run/reboot-required"), b"\n")?;
    std::fs::create_dir_all(root.path().join("var/lib/update-notifier"))?;
    std::fs::write(
        root.path()
            .join("var/lib/update-notifier/updates-available"),
        "12 updates can be installed immediately.\n8 of these updates are security updates.\n",
    )?;

    let status = read_os_update_status(root.path());
    assert!(status.reboot_required);
    assert_eq!(status.pending_updates, Some(12));
    assert_eq!(status.security_updates, Some(8));
    Ok(())
}
