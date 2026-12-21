//! Host user and group lookups for container user mappings.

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
        .is_some_and(|line| line.split_whitespace().nth(1).is_some_and(|uid| uid == "0"))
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
