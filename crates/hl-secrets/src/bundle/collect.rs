//! Collects `config/` and `secrets/` into deterministic archive entries.

use std::fs;
use std::path::Path;

use hl_core::PathLayout;

use super::archive::ArchiveEntry;
use crate::error::{SecretsError, SecretsResult};

pub(crate) fn collect_entries(layout: &PathLayout) -> SecretsResult<Vec<ArchiveEntry>> {
    let mut entries = Vec::new();
    for base in ["config", "secrets"] {
        let dir = layout.root().join(base);
        if dir.is_dir() {
            collect_dir(layout.root(), &dir, &mut entries)?;
        }
    }
    entries.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(entries)
}

fn collect_dir(root: &Path, dir: &Path, entries: &mut Vec<ArchiveEntry>) -> SecretsResult<()> {
    let mut children = fs::read_dir(dir)
        .map_err(|source| SecretsError::Io {
            path: dir.to_path_buf(),
            source,
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|source| SecretsError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
    children.sort_by_key(std::fs::DirEntry::file_name);

    for child in children {
        let file_type = child.file_type().map_err(|source| SecretsError::Io {
            path: child.path(),
            source,
        })?;
        let path = child.path();
        if file_type.is_dir() {
            collect_dir(root, &path, entries)?;
        } else if file_type.is_file() {
            if child.file_name().to_string_lossy().ends_with(".tmp") {
                continue;
            }
            let relative = path.strip_prefix(root).map_err(|_| {
                SecretsError::InvalidBundle(format!(
                    "{} is outside the control plane root",
                    path.display()
                ))
            })?;
            let normalized = relative
                .components()
                .map(|component| component.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            let contents = fs::read(&path).map_err(|source| SecretsError::Io {
                path: path.clone(),
                source,
            })?;
            entries.push(ArchiveEntry {
                path: normalized,
                contents,
            });
        }
    }
    Ok(())
}
