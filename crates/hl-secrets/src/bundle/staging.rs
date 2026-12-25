//! Stages verified bundle entries under `runtime/`, then swaps `config/` and `secrets/`.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use hl_core::{PathLayout, atomic_write, atomic_write_secret, chown_handoff};

use super::archive::ArchiveEntry;
use crate::error::{SecretsError, SecretsResult};
use crate::vault::secrets_io;

pub(crate) fn stage_and_promote(
    layout: &PathLayout,
    entries: &[ArchiveEntry],
) -> SecretsResult<()> {
    let staged = staging_root(layout);
    let outcome = extract(&staged, entries).and_then(|()| promote(layout, &staged));
    if let Err(source) = fs::remove_dir_all(&staged)
        && source.kind() != std::io::ErrorKind::NotFound
    {
        tracing_warn(&staged, &source);
    }
    outcome
}

fn extract(staged: &Path, entries: &[ArchiveEntry]) -> SecretsResult<()> {
    let mut relative_paths = Vec::with_capacity(entries.len());
    for entry in entries {
        relative_paths.push(validated_components(&entry.path)?);
    }

    for base in ["config", "secrets"] {
        let dir = staged.join(base);
        fs::create_dir_all(&dir).map_err(|source| SecretsError::Io {
            path: dir.clone(),
            source,
        })?;
        // Root-invoked imports hand the staged directories to the service
        // account before the promote rename publishes them.
        chown_handoff(&dir).map_err(secrets_io)?;
        restrict_dir(&dir);
    }
    restrict_dir(staged);

    for (entry, components) in entries.iter().zip(relative_paths) {
        let mut target = staged.to_path_buf();
        for component in &components {
            target.push(component);
        }
        let is_secret = components.first().is_some_and(|base| *base == "secrets");
        let result = if is_secret {
            atomic_write_secret(&target, &entry.contents)
        } else {
            atomic_write(&target, &entry.contents)
        };
        result.map_err(|source| SecretsError::Io {
            path: target,
            source: core_error(&source),
        })?;
    }

    Ok(())
}

fn promote(layout: &PathLayout, staged: &Path) -> SecretsResult<()> {
    let token = staging_token();
    let mut promoted: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();

    for name in ["config", "secrets"] {
        let staged_dir = staged.join(name);
        let target = layout.root().join(name);
        let backup = if target.exists() {
            let backup = layout.root().join(format!(".{name}.import-backup-{token}"));
            if let Err(source) = fs::rename(&target, &backup) {
                rollback(promoted);
                return Err(io_error(&target, source));
            }
            Some(backup)
        } else {
            None
        };

        if let Err(source) = fs::rename(&staged_dir, &target) {
            if let Some(backup) = &backup {
                let _ = fs::rename(backup, &target);
            }
            rollback(promoted);
            return Err(io_error(&target, source));
        }
        promoted.push((target, backup));
    }

    for (_, backup) in promoted {
        if let Some(backup) = backup {
            let _ = fs::remove_dir_all(&backup);
        }
    }
    Ok(())
}

fn rollback(promoted: Vec<(PathBuf, Option<PathBuf>)>) {
    for (target, backup) in promoted.into_iter().rev() {
        let _ = fs::remove_dir_all(&target);
        if let Some(backup) = backup {
            let _ = fs::rename(backup, &target);
        }
    }
}

fn validated_components(entry_path: &str) -> SecretsResult<Vec<String>> {
    let invalid = || SecretsError::InvalidBundle(format!("unsafe archive path: {entry_path}"));
    if entry_path.is_empty()
        || entry_path.starts_with('/')
        || entry_path.contains('\\')
        || entry_path.contains('\0')
    {
        return Err(invalid());
    }

    let components: Vec<&str> = entry_path.split('/').collect();
    if components.len() < 2 || !matches!(components[0], "config" | "secrets") {
        return Err(invalid());
    }
    if components
        .iter()
        .any(|component| component.is_empty() || matches!(*component, "." | ".."))
    {
        return Err(invalid());
    }
    Ok(components.into_iter().map(ToOwned::to_owned).collect())
}

fn staging_root(layout: &PathLayout) -> PathBuf {
    layout
        .runtime_dir()
        .join(format!("bundle-import-{}", staging_token()))
}

fn staging_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    format!("{}-{nanos}", std::process::id())
}

fn restrict_dir(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let perms = fs::Permissions::from_mode(hl_core::SECRETS_DIR_MODE);
    let _ = fs::set_permissions(dir, perms);
}

fn io_error(path: &Path, source: std::io::Error) -> SecretsError {
    SecretsError::Io {
        path: path.to_path_buf(),
        source,
    }
}

fn core_error(error: &hl_core::CoreError) -> std::io::Error {
    std::io::Error::other(error.to_string())
}

fn tracing_warn(path: &Path, source: &std::io::Error) {
    eprintln!(
        "warning: could not remove import staging {}: {source}",
        path.display()
    );
}
