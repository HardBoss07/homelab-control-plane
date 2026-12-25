//! POSIX permission mode checks that never follow symlinks.

use std::path::Path;

/// Checks that `path` carries the expected POSIX permission mode.
///
/// The link itself is inspected with `symlink_metadata`, so a substituted
/// symlink is rejected before its target is stat-ed. Both doctor surfaces
/// share this probe so the same host produces the same verdict everywhere.
pub fn check_mode(path: &Path, expected: u32) -> Result<String, String> {
    use std::os::unix::fs::PermissionsExt;
    let meta =
        std::fs::symlink_metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("{} is a symlink", path.display()));
    }
    let mode = meta.permissions().mode() & 0o777;
    if mode == expected {
        Ok(format!("{} has mode {mode:04o}", path.display()))
    } else {
        Err(format!(
            "{} has mode {mode:04o}, expected {expected:04o}",
            path.display()
        ))
    }
}
