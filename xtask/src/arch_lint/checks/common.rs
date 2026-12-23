//! Shared filesystem helpers for the architecture lint check modules.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

pub(super) fn content_of(path: &Path) -> Result<String> {
    fs::read_to_string(path).with_context(|| format!("failed to read file {}", path.display()))
}

/// Walks a directory tree, applying a callback to every regular file.
pub(super) fn walk_files<F>(dir: &Path, on_file: &mut F) -> Result<()>
where
    F: FnMut(&Path) -> Result<()>,
{
    let entries =
        fs::read_dir(dir).with_context(|| format!("failed to read directory {}", dir.display()))?;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            walk_files(&path, on_file)?;
        } else if file_type.is_file() {
            on_file(&path)?;
        }
    }
    Ok(())
}
