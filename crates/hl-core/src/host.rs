//! Host user and group lookups for container user mappings.

use crate::constants::HOMELAB_USER;
use crate::error::{CoreError, CoreResult};

/// Returns true when the current process runs with root privileges.
///
/// Reads the kernel task status instead of spawning `id`, so the check works
/// in minimal containers and never blocks on process creation.
#[must_use]
pub fn process_is_root() -> bool {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("Uid:"))
                .map(str::to_owned)
        })
        .is_some_and(|line| line.split_whitespace().nth(2).is_some_and(|uid| uid == "0"))
}

/// Resolves a Unix user name to its numeric uid and gid.
///
/// Returns `None` when the lookup is unsupported or the user does not exist.
#[must_use]
pub fn user_uid_gid(name: &str) -> Option<(u32, u32)> {
    let uid = id_value("-u", name)?;
    let gid = id_value("-g", name)?;
    Some((uid, gid))
}

fn id_value(flag: &str, name: &str) -> Option<u32> {
    let output = std::process::Command::new("id")
        .arg(flag)
        .arg(name)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()?.trim().parse().ok()
}

/// Resolves the `homelab` service account uid and gid.
///
/// Fails loudly with an actionable error naming `HOMELAB_USER` when the
/// account cannot be resolved, so callers never substitute a fabricated
/// uid/gid pair for container user mappings.
pub fn homelab_uid_gid() -> CoreResult<(u32, u32)> {
    homelab_uid_gid_with(user_uid_gid)
}

/// Resolves the service account through an injected user lookup.
///
/// Tests pass a fake lookup so the failure path is deterministic without
/// touching the host user database. Production resolves through `user_uid_gid`.
pub fn homelab_uid_gid_with(lookup: impl Fn(&str) -> Option<(u32, u32)>) -> CoreResult<(u32, u32)> {
    match lookup(HOMELAB_USER) {
        Some((uid, gid)) => Ok((uid, gid)),
        None => Err(CoreError::Validation(format!(
            "user `{HOMELAB_USER}` could not be resolved; create the service account with \
             `sudo useradd --system --shell /usr/sbin/nologin {HOMELAB_USER}`"
        ))),
    }
}
