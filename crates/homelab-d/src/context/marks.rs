//! Persisted daemon maintenance timestamps.

use super::DaemonContext;
use crate::error::DaemonResult;

impl DaemonContext {
    /// Persists the latest successful reconciliation timestamp.
    pub async fn mark_reconcile(&self, timestamp: u64) -> DaemonResult<()> {
        self.update_state(|state| {
            state.mark_reconcile(timestamp);
            ((), true)
        })
        .await
    }

    /// Persists the latest successful backup timestamp.
    pub async fn mark_backup(&self, timestamp: u64) -> DaemonResult<()> {
        self.update_state(|state| {
            state.mark_backup(timestamp);
            ((), true)
        })
        .await
    }

    /// Persists the latest successful repository integrity check.
    pub async fn mark_verify(&self, timestamp: u64, snapshots: usize) -> DaemonResult<()> {
        self.update_state(|state| {
            state.mark_verify(timestamp, snapshots);
            ((), true)
        })
        .await
    }

    /// Persists the latest scheduled update attempt for one stack.
    pub async fn mark_update(&self, stack: &str, timestamp: u64) -> DaemonResult<()> {
        self.update_state(|state| {
            state.mark_update(stack, timestamp);
            ((), true)
        })
        .await
    }
}
