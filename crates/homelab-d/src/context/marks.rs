//! Persisted daemon maintenance timestamps.

use super::DaemonContext;
use crate::error::DaemonResult;

impl DaemonContext {
    /// Persists the latest successful reconciliation timestamp.
    pub async fn mark_reconcile(&self, timestamp: u64) -> DaemonResult<()> {
        let mut state = self.state.lock().await;
        state.mark_reconcile(timestamp);
        Ok(state.save(&self.layout)?)
    }

    /// Persists the latest successful backup timestamp.
    pub async fn mark_backup(&self, timestamp: u64) -> DaemonResult<()> {
        let mut state = self.state.lock().await;
        state.mark_backup(timestamp);
        Ok(state.save(&self.layout)?)
    }

    /// Persists the latest successful repository integrity check.
    pub async fn mark_verify(&self, timestamp: u64, snapshots: usize) -> DaemonResult<()> {
        let mut state = self.state.lock().await;
        state.mark_verify(timestamp, snapshots);
        Ok(state.save(&self.layout)?)
    }

    /// Persists the latest scheduled update attempt for one stack.
    pub async fn mark_update(&self, stack: &str, timestamp: u64) -> DaemonResult<()> {
        let mut state = self.state.lock().await;
        state.mark_update(stack, timestamp);
        Ok(state.save(&self.layout)?)
    }
}
