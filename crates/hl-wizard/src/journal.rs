use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};

use hl_core::{PathLayout, TRANSACTIONS_DIR_MODE, atomic_write_secret};

use crate::error::{WizardError, WizardResult};
use crate::session::WizardSession;

/// Age after which an interrupted transaction journal is pruned.
pub const WIZARD_TRANSACTION_TTL_SECS: u64 = 86_400;

/// A resumable transaction discovered in `runtime/transactions/`.
#[derive(Debug, Clone)]
pub struct PendingTransaction {
    pub path: PathBuf,
    pub session: WizardSession,
}

/// Returns the journal path for a session.
#[must_use]
pub fn journal_path(layout: &PathLayout, session: &WizardSession) -> PathBuf {
    layout.transactions_dir().join(session.journal_file_name())
}

/// Atomically persists the session after a step transition.
pub fn save_session(layout: &PathLayout, session: &WizardSession) -> WizardResult<PathBuf> {
    harden_transactions_dir(layout)?;
    let path = journal_path(layout, session);
    let bytes = serde_json::to_vec_pretty(session)?;
    atomic_write_secret(&path, &bytes)?;
    Ok(path)
}

/// Scans `runtime/transactions/` for valid `.wizard.tmp` journals.
///
/// Malformed journals are skipped so one corrupt file cannot block recovery.
pub fn list_pending_transactions(layout: &PathLayout) -> WizardResult<Vec<PendingTransaction>> {
    let dir = layout.transactions_dir();
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let entries = fs::read_dir(&dir).map_err(|source| WizardError::Io {
        path: dir.clone(),
        source,
    })?;
    harden_transactions_dir(layout)?;

    let mut pending = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| WizardError::Io {
            path: dir.clone(),
            source,
        })?;
        let path = entry.path();
        if !is_journal(&path) {
            continue;
        }
        match resume_transaction(&path) {
            Ok(session) => pending.push(PendingTransaction { path, session }),
            Err(_) => continue,
        }
    }

    pending.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(pending)
}

/// Loads a single journal file back into a session.
pub fn resume_transaction(path: &Path) -> WizardResult<WizardSession> {
    let bytes = fs::read(path).map_err(|source| WizardError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let session: WizardSession = serde_json::from_slice(&bytes)?;
    harden_file(path, 0o600)?;
    Ok(session)
}

/// Removes `.wizard.tmp` journals older than the 24h transaction TTL.
///
/// The returned paths are sorted so callers and tests see deterministic order.
pub fn prune_expired_transactions(layout: &PathLayout, now: u64) -> WizardResult<Vec<PathBuf>> {
    prune_expired_transactions_except(layout, now, &BTreeSet::new())
}

/// Removes expired `.wizard.tmp` journals while keeping live session ids.
///
/// Live sessions supplied by the caller are never deleted even when their
/// journal is old, so a long-running active wizard cannot lose its state.
pub fn prune_expired_transactions_except(
    layout: &PathLayout,
    now: u64,
    active_ids: &BTreeSet<String>,
) -> WizardResult<Vec<PathBuf>> {
    let dir = layout.transactions_dir();
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let entries = fs::read_dir(&dir).map_err(|source| WizardError::Io {
        path: dir.clone(),
        source,
    })?;
    harden_transactions_dir(layout)?;
    let mut removed = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| WizardError::Io {
            path: dir.clone(),
            source,
        })?;
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !metadata.file_type().is_file() || !is_journal(&path) {
            continue;
        }
        let session = match resume_transaction(&path) {
            Ok(session) => session,
            Err(_) => {
                let _ = harden_file(&path, 0o600);
                let modified = fs::metadata(&path)
                    .and_then(|metadata| metadata.modified())
                    .ok()
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|duration| duration.as_secs());
                if modified
                    .is_none_or(|mtime| now.saturating_sub(mtime) >= WIZARD_TRANSACTION_TTL_SECS)
                {
                    discard_transaction(&path)?;
                    removed.push(path);
                }
                continue;
            }
        };
        if active_ids.contains(&session.id) {
            continue;
        }
        if now.saturating_sub(session.created_at) >= WIZARD_TRANSACTION_TTL_SECS {
            discard_transaction(&path)?;
            removed.push(path);
        }
    }
    removed.sort();
    Ok(removed)
}

/// Deletes an interrupted journal file.
pub fn discard_transaction(path: &Path) -> WizardResult<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(WizardError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Deletes the journal belonging to a committed session.
pub fn delete_session_journal(layout: &PathLayout, session: &WizardSession) -> WizardResult<()> {
    discard_transaction(&journal_path(layout, session))
}

fn harden_transactions_dir(layout: &PathLayout) -> WizardResult<()> {
    let dir = layout.transactions_dir();
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent).map_err(|source| WizardError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    match fs::DirBuilder::new()
        .mode(TRANSACTIONS_DIR_MODE)
        .create(&dir)
    {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(source) => {
            return Err(WizardError::Io {
                path: dir.clone(),
                source,
            });
        }
    }
    harden_file(&dir, TRANSACTIONS_DIR_MODE)?;
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !is_journal(&path) {
                continue;
            }
            let Ok(metadata) = fs::symlink_metadata(&path) else {
                continue;
            };
            if !metadata.file_type().is_file() {
                continue;
            }
            harden_file(&path, 0o600)?;
        }
    }
    Ok(())
}

fn harden_file(path: &Path, mode: u32) -> WizardResult<()> {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).map_err(|source| WizardError::Io {
        path: path.to_path_buf(),
        source,
    })
}

fn is_journal(path: &Path) -> bool {
    path.is_file()
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".wizard.tmp"))
}
