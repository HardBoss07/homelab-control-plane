//! Shared ownership handoff for control plane filesystem writes.
//!
//! The daemon runs as the unprivileged `homelab` user while operators may run
//! `hl-cli` as root for initialization and recovery. Every file or directory
//! created inside the homelab root by a root process is handed to the
//! `homelab` user and group so the daemon never inherits root-owned state.

use std::fs;
use std::path::Path;

use crate::constants::HOMELAB_USER;
use crate::error::{CoreError, CoreResult};
use crate::host::{process_is_root, user_uid_gid};

/// Returns the ownership pair for the homelab service account, or `None` when
/// the process is unprivileged and created files are already owned correctly.
///
/// Fails with an actionable error when the process runs as root but the
/// service account cannot be resolved, because leaving root-owned files
/// behind would lock the daemon out of its own state.
pub fn handoff_owner() -> CoreResult<Option<(u32, u32)>> {
    if !process_is_root() {
        return Ok(None);
    }
    match user_uid_gid(HOMELAB_USER) {
        Some((uid, gid)) => Ok(Some((uid, gid))),
        None => Err(CoreError::Validation(format!(
            "running as root but user `{HOMELAB_USER}` could not be resolved; create the \
             service account with `sudo useradd --system --shell /usr/sbin/nologin {HOMELAB_USER}` \
             before writing control plane files"
        ))),
    }
}

/// Hands one file or directory to the `homelab` user when running as root.
///
/// Unprivileged runs keep the invoking user's ownership and perform no lookup.
pub fn chown_handoff(path: &Path) -> CoreResult<()> {
    let Some((uid, gid)) = handoff_owner()? else {
        return Ok(());
    };
    std::os::unix::fs::chown(path, Some(uid), Some(gid)).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })
}

/// Creates a directory tree and hands the deepest directory to the `homelab`
/// user when running as root.
pub fn create_dir_handoff(path: &Path) -> CoreResult<()> {
    fs::create_dir_all(path).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    chown_handoff(path)
}

/// Recursively hands a directory tree to the `homelab` user when running as
/// root. Used for Git checkouts that the daemon later updates in place.
///
/// Symlinks are re-owned as links and never followed.
pub fn handoff_tree(path: &Path) -> CoreResult<()> {
    let Some((uid, gid)) = handoff_owner()? else {
        return Ok(());
    };
    handoff_tree_inner(path, uid, gid)
}

fn handoff_tree_inner(path: &Path, uid: u32, gid: u32) -> CoreResult<()> {
    std::os::unix::fs::lchown(path, Some(uid), Some(gid)).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let root = fs::symlink_metadata(path).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if !root.is_dir() {
        return Ok(());
    }
    let entries = fs::read_dir(path).map_err(|source| CoreError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| CoreError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let path = entry.path();
        let file_type = entry.file_type().map_err(|source| CoreError::Io {
            path: path.clone(),
            source,
        })?;
        if file_type.is_dir() {
            handoff_tree_inner(&path, uid, gid)?;
        } else {
            std::os::unix::fs::lchown(&path, Some(uid), Some(gid)).map_err(|source| {
                CoreError::Io {
                    path: path.clone(),
                    source,
                }
            })?;
        }
    }
    Ok(())
}
