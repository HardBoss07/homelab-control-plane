//! Bind-source validation helpers for rendered Compose files.

use std::path::{Component, Path, PathBuf};

use hl_core::PathLayout;

use super::BindSource;
use crate::error::{DockerError, DockerResult};

/// Resolves a raw bind source against the Compose project directory.
///
/// Returns `None` for `~` sources when the home directory is unknown.
fn resolve_source(base_dir: &Path, raw: &str) -> Option<PathBuf> {
    if let Some(rest) = raw.strip_prefix('~') {
        let home = std::env::var_os("HOME")?;
        let trimmed = rest.trim_start_matches('/');
        Some(if trimmed.is_empty() {
            PathBuf::from(home)
        } else {
            PathBuf::from(home).join(trimmed)
        })
    } else if Path::new(raw).is_absolute() {
        Some(PathBuf::from(raw))
    } else {
        Some(base_dir.join(raw))
    }
}

/// Validates one bind source and returns the path that must exist on the host.
///
/// Returns `Ok(None)` when the source lives outside the data directory. Errors
/// when the source escapes the data directory through `..` components or
/// symlinks.
pub(super) fn bind_source_target(
    layout: &PathLayout,
    source: &BindSource,
    base_dir: &Path,
) -> DockerResult<Option<PathBuf>> {
    let Some(resolved) = resolve_source(base_dir, &source.source) else {
        return Ok(None);
    };
    if !resolved.starts_with(layout.data_dir()) {
        return Ok(None);
    }
    if resolved
        .components()
        .any(|component| component == Component::ParentDir)
    {
        return Err(DockerError::BindMountRejected {
            raw_source: source.source.clone(),
            reason: "contains '..' which could escape the data directory".to_owned(),
        });
    }
    if let Some(existing) = longest_existing_ancestor(&resolved) {
        let existing_meta = existing.symlink_metadata().ok();
        if existing_meta
            .as_ref()
            .is_some_and(|metadata| metadata.file_type().is_symlink())
        {
            match (existing.canonicalize(), layout.data_dir().canonicalize()) {
                (Ok(existing_canon), Ok(data_canon))
                    if !existing_canon.starts_with(&data_canon) =>
                {
                    return Err(DockerError::BindMountRejected {
                        raw_source: source.source.clone(),
                        reason: "resolves outside the data directory through a symlink".to_owned(),
                    });
                }
                (Err(_), _) => {
                    return Err(DockerError::BindMountRejected {
                        raw_source: source.source.clone(),
                        reason: "resolves through a dangling symlink".to_owned(),
                    });
                }
                _ => {}
            }
        } else if let (Ok(existing_canon), Ok(data_canon)) =
            (existing.canonicalize(), layout.data_dir().canonicalize())
            && !existing_canon.starts_with(&data_canon)
        {
            return Err(DockerError::BindMountRejected {
                raw_source: source.source.clone(),
                reason: "resolves outside the data directory through a symlink".to_owned(),
            });
        }
    }
    Ok(Some(resolved))
}

/// Returns the longest existing ancestor of a path, including the path itself.
fn longest_existing_ancestor(path: &Path) -> Option<&Path> {
    let mut cursor: &Path = path;
    loop {
        if cursor.symlink_metadata().is_ok() {
            return Some(cursor);
        }
        cursor = cursor.parent()?;
    }
}
