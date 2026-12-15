//! Host user and group lookups for container user mappings.

/// Resolves a Unix user name to its numeric uid and gid.
///
/// Returns `None` when the lookup is unsupported or the user does not exist.
#[must_use]
pub fn user_uid_gid(name: &str) -> Option<(u32, u32)> {
    #[cfg(unix)]
    {
        let uid = id_value("-u", name)?;
        let gid = id_value("-g", name)?;
        Some((uid, gid))
    }
    #[cfg(not(unix))]
    {
        let _ = name;
        None
    }
}

#[cfg(unix)]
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
