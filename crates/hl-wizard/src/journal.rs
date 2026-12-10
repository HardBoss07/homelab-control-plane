use std::fs;
use std::path::{Path, PathBuf};

use hl_core::{PathLayout, atomic_write};

use crate::error::{WizardError, WizardResult};
use crate::session::WizardSession;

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
    let path = journal_path(layout, session);
    let bytes = serde_json::to_vec_pretty(session)?;
    atomic_write(&path, &bytes)?;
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
    Ok(session)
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

fn is_journal(path: &Path) -> bool {
    path.is_file()
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".wizard.tmp"))
}
