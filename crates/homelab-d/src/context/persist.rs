//! Version-guarded serialized persistence for daemon state.

use std::sync::atomic::{AtomicU64, Ordering};

use tokio::sync::Mutex;

use super::DaemonContext;
use crate::error::{DaemonError, DaemonResult};
use crate::state::DaemonState;

/// Monotonic state revision and the last revision durably written to disk.
pub(super) struct Persistence {
    revision: AtomicU64,
    persisted: Mutex<u64>,
}

impl Default for Persistence {
    fn default() -> Self {
        Self {
            revision: AtomicU64::new(0),
            persisted: Mutex::new(0),
        }
    }
}

impl Persistence {
    fn bump_revision(&self) -> u64 {
        self.revision.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
    }
}

impl DaemonContext {
    /// Clones the current daemon state snapshot.
    pub async fn state_snapshot(&self) -> DaemonState {
        self.state.lock().await.clone()
    }

    /// Applies one memory-only mutation under the state lock and persists the
    /// clone outside the lock when the mutation reports a change.
    pub(super) async fn update_state<R>(
        &self,
        mutate: impl FnOnce(&mut DaemonState) -> (R, bool),
    ) -> DaemonResult<R> {
        let (result, snapshot) = {
            let mut state = self.state.lock().await;
            let (result, changed) = mutate(&mut state);
            let snapshot = changed.then(|| {
                let revision = self.persistence.bump_revision();
                (state.clone(), revision)
            });
            (result, snapshot)
        };
        if let Some((state, revision)) = snapshot {
            self.persist_state(state, revision).await?;
        }
        Ok(result)
    }

    async fn persist_state(&self, state: DaemonState, revision: u64) -> DaemonResult<()> {
        let mut persisted = self.persistence.persisted.lock().await;
        if *persisted >= revision {
            return Ok(());
        }
        let layout = self.layout.clone();
        let result = tokio::task::spawn_blocking(move || state.save(&layout))
            .await
            .map_err(|error| DaemonError::Task(error.to_string()))?;
        result.map_err(DaemonError::from)?;
        *persisted = revision;
        Ok(())
    }
}
