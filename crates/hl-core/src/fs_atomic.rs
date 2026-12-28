use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::error::{CoreError, CoreResult};
use crate::ownership::handoff_owner;

/// POSIX mode enforced on materialized secret files.
pub const SECRET_FILE_MODE: u32 = 0o600;

/// Writes bytes to `target` atomically via a temporary sibling file and `sync_all`.
///
/// When the process runs as root, the file and its parent directory are handed
/// to the `homelab` service account so the daemon keeps access to its own
/// state after `sudo hl-cli` runs.
pub fn atomic_write(target: &Path, contents: &[u8]) -> CoreResult<()> {
    write_atomic_inner(target, contents, false, true)
}

/// Writes a UTF-8 string to `target` atomically.
pub fn atomic_write_str(target: &Path, contents: &str) -> CoreResult<()> {
    atomic_write(target, contents.as_bytes())
}

/// Writes sensitive bytes to `target` atomically with `0600` permissions on Unix.
pub fn atomic_write_secret(target: &Path, contents: &[u8]) -> CoreResult<()> {
    write_atomic_inner(target, contents, true, true)
}

/// Atomically writes bytes without the `homelab` ownership handoff.
///
/// Reserved for paths outside the homelab root that must keep the ownership
/// of the creating user, such as systemd unit drop-ins.
pub fn atomic_write_unmanaged(target: &Path, contents: &[u8]) -> CoreResult<()> {
    write_atomic_inner(target, contents, false, false)
}

/// Writes sensitive bytes with `0600` permissions but without the ownership
/// handoff, for operator-chosen destinations outside the homelab root such as
/// recovery bundle exports.
pub fn atomic_write_secret_unmanaged(target: &Path, contents: &[u8]) -> CoreResult<()> {
    write_atomic_inner(target, contents, true, false)
}

/// Computes a lowercase hexadecimal SHA-256 digest of `data`.
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

/// Returns the `.previous` sibling path for a Compose file target.
#[must_use]
pub fn previous_path(target: &Path) -> PathBuf {
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("compose.yml");
    target.with_file_name(format!("{name}.previous"))
}

fn write_atomic_inner(
    target: &Path,
    contents: &[u8],
    restrict_perms: bool,
    handoff: bool,
) -> CoreResult<()> {
    // Resolve the handoff owner once so a root run fails before any write
    // when the service account is missing.
    let owner = if handoff { handoff_owner()? } else { None };

    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| CoreError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
        if let Some((uid, gid)) = owner {
            std::os::unix::fs::chown(parent, Some(uid), Some(gid)).map_err(|source| {
                CoreError::Io {
                    path: parent.to_path_buf(),
                    source,
                }
            })?;
        }
    }

    let tmp_path = temp_sibling_path(target);
    match fs::remove_file(&tmp_path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(source) => {
            return Err(CoreError::Io {
                path: tmp_path,
                source,
            });
        }
    }
    let mut options = OpenOptions::new();
    options.create(true).write(true).truncate(true);
    if restrict_perms {
        options.mode(SECRET_FILE_MODE);
    }
    let mut file = options.open(&tmp_path).map_err(|source| CoreError::Io {
        path: tmp_path.clone(),
        source,
    })?;

    // Hand the file to the service account before it becomes visible at the
    // final path, so a crash can never publish a root-owned file.
    if let Some((uid, gid)) = owner {
        std::os::unix::fs::chown(&tmp_path, Some(uid), Some(gid)).map_err(|source| {
            CoreError::Io {
                path: tmp_path.clone(),
                source,
            }
        })?;
    }

    file.write_all(contents).map_err(|source| CoreError::Io {
        path: tmp_path.clone(),
        source,
    })?;
    file.sync_all().map_err(|source| CoreError::Io {
        path: tmp_path.clone(),
        source,
    })?;
    drop(file);

    fs::rename(&tmp_path, target).map_err(|source| CoreError::Io {
        path: target.to_path_buf(),
        source,
    })?;

    // Persist the rename itself so a crash cannot resurrect the old file.
    if let Some(parent) = target.parent()
        && !parent.as_os_str().is_empty()
        && let Ok(dir) = fs::File::open(parent)
    {
        dir.sync_all().map_err(|source| CoreError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    Ok(())
}

fn temp_sibling_path(target: &Path) -> PathBuf {
    let mut os: OsString = target.as_os_str().to_os_string();
    os.push(".tmp");
    PathBuf::from(os)
}
