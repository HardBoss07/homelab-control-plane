//! Append-only JSONL audit log for drift repairs, deployments, and TOTP actions.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};

use hl_core::PathLayout;
use serde::{Deserialize, Serialize};

use crate::clock::now_unix;
use crate::error::{DaemonError, DaemonResult};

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
    TotpAction,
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

/// Append-only writer for `runtime/audit.jsonl`.
#[derive(Debug, Clone)]
pub struct AuditLogger {
    path: PathBuf,
}

impl AuditLogger {
    /// Creates a logger for an explicit audit file path.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// Creates a logger writing to `PathLayout::audit_log_path`.
    #[must_use]
    pub fn for_layout(layout: &PathLayout) -> Self {
        Self::new(layout.audit_log_path())
    }

    /// Returns the audit file path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Appends one event as a JSON line without rewriting earlier entries.
    pub fn append(&self, event: &AuditEvent) -> DaemonResult<()> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|source| DaemonError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }

        let mut line = serde_json::to_string(event)?;
        line.push('\n');

        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|source| DaemonError::Io {
                path: self.path.clone(),
                source,
            })?;
        file.write_all(line.as_bytes())
            .map_err(|source| DaemonError::Io {
                path: self.path.clone(),
                source,
            })?;
        file.sync_data().map_err(|source| DaemonError::Io {
            path: self.path.clone(),
            source,
        })?;
        Ok(())
    }

    /// Reads every recorded event in file order.
    pub fn read_all(&self) -> DaemonResult<Vec<AuditEvent>> {
        let text = match std::fs::read_to_string(&self.path) {
            Ok(text) => text,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(DaemonError::Io {
                    path: self.path.clone(),
                    source,
                });
            }
        };

        text.lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str(line).map_err(DaemonError::from))
            .collect()
    }
}
