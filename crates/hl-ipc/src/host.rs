//! Host OS update visibility shared by the daemon and terminal dashboard.

use serde::{Deserialize, Serialize};

/// Marker file created by apt when a reboot is required.
pub const REBOOT_REQUIRED_PATH: &str = "/var/run/reboot-required";
/// update-notifier file listing installable updates, when present.
pub const UPDATES_AVAILABLE_PATH: &str = "/var/lib/update-notifier/updates-available";

/// Host OS update visibility for unprivileged operators.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OsUpdateStatus {
    pub reboot_required: bool,
    pub pending_updates: Option<u32>,
    pub security_updates: Option<u32>,
}

/// Reads host OS update state from the standard system paths.
#[must_use]
pub fn os_update_status() -> OsUpdateStatus {
    read_os_update_status(std::path::Path::new("/"))
}

/// Reads host OS update state beneath `root`, which keeps tests unprivileged.
#[must_use]
pub fn read_os_update_status(root: &std::path::Path) -> OsUpdateStatus {
    let reboot_required = root
        .join(REBOOT_REQUIRED_PATH.trim_start_matches('/'))
        .is_file();
    let updates =
        std::fs::read_to_string(root.join(UPDATES_AVAILABLE_PATH.trim_start_matches('/'))).ok();
    let (pending_updates, security_updates) = updates
        .as_deref()
        .map(parse_updates_available)
        .unwrap_or_default();
    OsUpdateStatus {
        reboot_required,
        pending_updates,
        security_updates,
    }
}

fn parse_updates_available(text: &str) -> (Option<u32>, Option<u32>) {
    let mut pending = None;
    let mut security = None;
    for line in text.lines() {
        let number = line
            .split_whitespace()
            .next()
            .and_then(|token| token.parse::<u32>().ok());
        if line.contains("security") {
            security = security.or(number);
        } else if pending.is_none() {
            pending = number;
        }
    }
    (pending, security)
}
