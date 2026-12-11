//! Atomic JSON daemon state: capped deployment history, digests, and timestamps.

use std::collections::BTreeMap;
use std::io::ErrorKind;

use hl_core::{PathLayout, atomic_write_str};
use serde::{Deserialize, Serialize};

use crate::error::{DaemonError, DaemonResult};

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
}

impl DaemonState {
    /// Loads `runtime/state.json`, returning empty state when the file is absent.
    pub fn load(layout: &PathLayout) -> DaemonResult<Self> {
        let path = layout.state_path();
        match std::fs::read_to_string(&path) {
            Ok(text) => Ok(serde_json::from_str(&text)?),
            Err(source) if source.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(DaemonError::Io { path, source }),
        }
    }

    /// Persists the state atomically to `runtime/state.json`.
    pub fn save(&self, layout: &PathLayout) -> DaemonResult<()> {
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        atomic_write_str(&layout.state_path(), &text)?;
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
    ) -> DaemonResult<()> {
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
}
