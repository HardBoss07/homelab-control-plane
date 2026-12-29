//! Atomic JSON daemon state: capped deployment history, digests, and timestamps.

use std::collections::BTreeMap;
use std::io::ErrorKind;

use hl_core::{PathLayout, atomic_write_secret};
use serde::{Deserialize, Serialize};

use crate::clock::now_unix;
use crate::error::{StorageError, StorageResult};

/// Maximum number of retained deployments per stack.
pub const MAX_DEPLOYMENTS_PER_STACK: usize = 10;

/// Origin of a deployment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TriggerSource {
    Webhook,
    Manual,
    Scheduler,
    Rollback,
}

/// One recorded stack deployment supporting rollback lookup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeploymentRecord {
    pub image: String,
    pub digest: String,
    pub timestamp: u64,
    pub trigger: TriggerSource,
}

/// Result of one image update attempt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateOutcome {
    pub stack: String,
    pub previous_digest: Option<String>,
    pub digest: String,
    /// True when the new digest differs from the recorded previous digest.
    pub changed: bool,
    /// True when the health gate reverted to the previous digest.
    pub rolled_back: bool,
}

/// Summary of one ingress reconciliation pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconcileSummary {
    pub local_repaired: bool,
    pub tunnel_rules: usize,
    pub dns_changes: usize,
    pub access_policies: usize,
}

/// Durable daemon state persisted atomically to `runtime/state.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DaemonState {
    pub deployments: BTreeMap<String, Vec<DeploymentRecord>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rollback_targets: BTreeMap<String, DeploymentRecord>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_reconcile: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_backup: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_verify: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verified_snapshots: Option<usize>,
    /// Unix timestamp of the last scheduled update per stack.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub update_runs: BTreeMap<String, u64>,
}

impl DaemonState {
    /// Loads `runtime/state.json`, recovering from a corrupt file when possible.
    pub fn load(layout: &PathLayout) -> StorageResult<Self> {
        let path = layout.state_path();
        harden_state_file(&path)?;
        harden_state_file(&backup_path(layout))?;
        match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(state) => Ok(state),
                Err(error) => Self::recover_corrupt(layout, &path, &error),
            },
            Err(source) if source.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(StorageError::Io { path, source }),
        }
    }

    /// Quarantines a corrupt `state.json`, then restores the backup or empty state.
    fn recover_corrupt(
        layout: &PathLayout,
        path: &std::path::Path,
        error: &serde_json::Error,
    ) -> StorageResult<Self> {
        let stamp = now_unix();
        let quarantine = layout
            .runtime_dir()
            .join(format!("state.json.corrupt.{stamp}"));
        if let Err(source) = std::fs::rename(path, &quarantine) {
            tracing::error!(%error, %source, "corrupt state.json could not be quarantined");
        } else {
            tracing::error!(%error, path = %quarantine.display(), "quarantined corrupt state.json");
        }

        let backup = backup_path(layout);
        match std::fs::read_to_string(&backup) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(state) => {
                    tracing::warn!("recovered daemon state from state.json.bak");
                    Ok(state)
                }
                Err(backup_error) => {
                    tracing::error!(%backup_error, "state.json.bak is corrupt; starting empty");
                    Ok(Self::default())
                }
            },
            Err(source) => {
                tracing::error!(
                    %source,
                    "no usable state.json.bak; starting with empty daemon state"
                );
                Ok(Self::default())
            }
        }
    }

    /// Persists the state atomically to `runtime/state.json` and a backup copy.
    pub fn save(&self, layout: &PathLayout) -> StorageResult<()> {
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        atomic_write_secret(&layout.state_path(), text.as_bytes())?;
        atomic_write_secret(&backup_path(layout), text.as_bytes())?;
        Ok(())
    }

    /// Appends a deployment and keeps only the newest entries for the stack.
    pub fn record_deployment(&mut self, stack: &str, record: DeploymentRecord) {
        let history = self.deployments.entry(stack.to_owned()).or_default();
        history.push(record);
        let excess = history.len().saturating_sub(MAX_DEPLOYMENTS_PER_STACK);
        if excess > 0 {
            history.drain(..excess);
        }
    }

    /// Records and persists one deployment in a single step.
    pub fn save_deployment(
        &mut self,
        layout: &PathLayout,
        stack: &str,
        record: DeploymentRecord,
    ) -> StorageResult<()> {
        self.record_deployment(stack, record);
        self.save(layout)
    }

    /// Returns the retained deployment history for a stack, oldest first.
    #[must_use]
    pub fn history(&self, stack: &str) -> &[DeploymentRecord] {
        match self.deployments.get(stack) {
            Some(history) => history.as_slice(),
            None => &[],
        }
    }

    /// Returns the most recent deployment for a stack.
    #[must_use]
    pub fn current(&self, stack: &str) -> Option<&DeploymentRecord> {
        self.history(stack).last()
    }

    /// Returns the deployment before the most recent one.
    #[must_use]
    pub fn previous_record(&self, stack: &str) -> Option<&DeploymentRecord> {
        let history = self.history(stack);
        let index = history.len().checked_sub(2)?;
        history.get(index)
    }

    /// Returns the digest of the deployment before the most recent one.
    #[must_use]
    pub fn previous_digest(&self, stack: &str) -> Option<&str> {
        self.previous_record(stack)
            .map(|record| record.digest.as_str())
    }

    /// Persists the pre-deployment record so a failed health gate can revert.
    pub fn set_rollback_target(&mut self, stack: &str, record: DeploymentRecord) {
        self.rollback_targets.insert(stack.to_owned(), record);
    }

    /// Returns the saved pre-deployment record, if any.
    #[must_use]
    pub fn rollback_target(&self, stack: &str) -> Option<&DeploymentRecord> {
        self.rollback_targets.get(stack)
    }

    /// Removes and returns the saved pre-deployment record.
    pub fn take_rollback_target(&mut self, stack: &str) -> Option<DeploymentRecord> {
        self.rollback_targets.remove(stack)
    }

    /// Records the latest successful ingress reconciliation timestamp.
    pub fn mark_reconcile(&mut self, timestamp: u64) {
        self.last_reconcile = Some(timestamp);
    }

    /// Records the latest successful backup timestamp.
    pub fn mark_backup(&mut self, timestamp: u64) {
        self.last_backup = Some(timestamp);
    }

    /// Records the latest successful repository integrity check.
    pub fn mark_verify(&mut self, timestamp: u64, snapshots: usize) {
        self.last_verify = Some(timestamp);
        self.verified_snapshots = Some(snapshots);
    }

    /// Records the latest scheduled update attempt for a stack.
    pub fn mark_update(&mut self, stack: &str, timestamp: u64) {
        self.update_runs.insert(stack.to_owned(), timestamp);
    }

    /// Returns the latest scheduled update attempt for a stack.
    #[must_use]
    pub fn last_update(&self, stack: &str) -> Option<u64> {
        self.update_runs.get(stack).copied()
    }
}

fn backup_path(layout: &PathLayout) -> std::path::PathBuf {
    layout.state_path().with_extension("json.bak")
}

fn harden_state_file(path: &std::path::Path) -> StorageResult<()> {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(source) => Err(StorageError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}
