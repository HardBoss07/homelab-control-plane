//! Append-only size-rotated JSONL event journal for control-plane actions.

use std::fs::{DirBuilder, OpenOptions, Permissions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use hl_core::{JOURNAL_ARCHIVE_SUFFIX, JOURNAL_MAX_BYTES, LOGS_DIR_MODE, PathLayout};
use serde::{Deserialize, Serialize};

const JOURNAL_FILE_MODE: u32 = 0o600;

use crate::clock::now_unix;
use crate::error::{StorageError, StorageResult};

/// Category of an audited daemon action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AuditKind {
    DriftRepair,
    WebhookDeploy,
    Reconcile,
    Backup,
    Rollback,
    AutoRollback,
    ImageUpdate,
    IntegrityCheck,
    Restore,
    TotpAction,
    StackLifecycle,
    StackRemoved,
    SecretChanged,
    Auth,
    Apply,
}

/// One newline-delimited JSON audit record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEvent {
    pub timestamp: u64,
    pub kind: AuditKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    pub detail: String,
}

impl AuditEvent {
    /// Builds an event stamped with the current Unix time.
    #[must_use]
    pub fn new(kind: AuditKind, stack: Option<String>, detail: impl Into<String>) -> Self {
        Self {
            timestamp: now_unix(),
            kind,
            stack,
            actor: None,
            detail: detail.into(),
        }
    }

    /// Attaches the operator identity that performed the action.
    #[must_use]
    pub fn with_actor(mut self, actor: impl Into<String>) -> Self {
        self.actor = Some(actor.into());
        self
    }
}

/// Append-only, size-rotated writer for `logs/events.jsonl`.
#[derive(Debug, Clone)]
pub struct AuditLogger {
    path: PathBuf,
    max_bytes: u64,
}

impl AuditLogger {
    /// Creates a logger for an explicit journal file path.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            max_bytes: JOURNAL_MAX_BYTES,
        }
    }

    /// Overrides the rotation size cap. Intended for tests.
    #[must_use]
    pub fn with_max_bytes(mut self, max_bytes: u64) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    /// Creates a logger writing to `PathLayout::journal_path`.
    #[must_use]
    pub fn for_layout(layout: &PathLayout) -> Self {
        Self::new(layout.journal_path())
    }

    /// Returns the journal file path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns the path of the single retained archive.
    #[must_use]
    pub fn archive_path(&self) -> PathBuf {
        let mut name = self.path.clone().into_os_string();
        name.push(JOURNAL_ARCHIVE_SUFFIX);
        PathBuf::from(name)
    }

    /// Appends one event as a JSON line, rotating at the size cap.
    pub fn append(&self, event: &AuditEvent) -> StorageResult<()> {
        let result = self.try_append(event);
        if let Err(error) = &result {
            tracing::error!(
                path = %self.path.display(),
                %error,
                "failed to append event journal record"
            );
        }
        result
    }

    fn try_append(&self, event: &AuditEvent) -> StorageResult<()> {
        self.ensure_journal_dir()?;
        self.rotate_if_needed()?;

        let mut line = serde_json::to_string(event)?;
        line.push('\n');

        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(JOURNAL_FILE_MODE)
            .open(&self.path)
            .map_err(|source| StorageError::Io {
                path: self.path.clone(),
                source,
            })?;
        file.set_permissions(Permissions::from_mode(JOURNAL_FILE_MODE))
            .map_err(|source| StorageError::Io {
                path: self.path.clone(),
                source,
            })?;
        let mut file = file;
        file.write_all(line.as_bytes())
            .map_err(|source| StorageError::Io {
                path: self.path.clone(),
                source,
            })?;
        file.sync_data().map_err(|source| StorageError::Io {
            path: self.path.clone(),
            source,
        })?;
        Ok(())
    }

    fn ensure_journal_dir(&self) -> StorageResult<()> {
        let Some(parent) = self.path.parent() else {
            return Ok(());
        };
        if parent.as_os_str().is_empty() {
            return Ok(());
        }
        DirBuilder::new()
            .recursive(true)
            .mode(LOGS_DIR_MODE)
            .create(parent)
            .map_err(|source| StorageError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        std::fs::set_permissions(parent, Permissions::from_mode(LOGS_DIR_MODE)).map_err(
            |source| StorageError::Io {
                path: parent.to_path_buf(),
                source,
            },
        )?;
        Ok(())
    }

    /// Reads the archive and current journal in chronological file order.
    pub fn read_all(&self) -> StorageResult<Vec<AuditEvent>> {
        let mut events = self.read_file(&self.archive_path())?;
        events.extend(self.read_file(&self.path)?);
        Ok(events)
    }

    fn read_file(&self, path: &Path) -> StorageResult<Vec<AuditEvent>> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(StorageError::Io {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };

        text.lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str(line).map_err(StorageError::from))
            .collect()
    }

    fn rotate_if_needed(&self) -> StorageResult<()> {
        let Ok(metadata) = std::fs::metadata(&self.path) else {
            return Ok(());
        };
        if metadata.len() < self.max_bytes {
            return Ok(());
        }
        let archive = self.archive_path();
        match std::fs::remove_file(&archive) {
            Ok(()) => {}
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(StorageError::Io {
                    path: archive,
                    source,
                });
            }
        }
        std::fs::rename(&self.path, &archive).map_err(|source| StorageError::Io {
            path: archive,
            source,
        })
    }
}
