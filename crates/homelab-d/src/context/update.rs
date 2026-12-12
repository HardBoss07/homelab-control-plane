//! Digest-pinned image updates with optional pre-update backup and rollback.

use hl_core::UpdateMode;
use serde::{Deserialize, Serialize};

use super::DaemonContext;
use crate::audit::{AuditEvent, AuditKind};
use crate::error::{DaemonError, DaemonResult};
use crate::state::TriggerSource;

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

impl DaemonContext {
    /// Pulls and redeploys one `pinned_digest` stack.
    ///
    /// Records the previous digest before the new one starts, optionally runs a
    /// Restic backup first, and relies on the deploy health gate to revert when
    /// the new image fails its policy timeout.
    pub async fn update_stack(&self, stack_name: &str) -> DaemonResult<UpdateOutcome> {
        let stack = self.load_stack(stack_name).await?;
        if stack.update.mode != UpdateMode::PinnedDigest {
            return Err(DaemonError::Ipc(format!(
                "stack '{stack_name}' is not configured for pinned_digest updates"
            )));
        }

        let previous_digest = {
            let state = self.state.lock().await;
            state
                .current(stack_name)
                .map(|record| record.digest.clone())
        };

        if stack.update.pre_update_backup
            && let Some(credentials) = self.backup_credentials_now().await?
        {
            crate::scheduler::backup_pass(self, credentials.repository, credentials.password)
                .await?;
        }

        let record = self
            .deploy_stack(stack_name, TriggerSource::Scheduler)
            .await?;
        let changed = previous_digest.as_deref() != Some(record.digest.as_str());
        let rolled_back = record.trigger == TriggerSource::Rollback;
        if changed {
            self.audit.append(&AuditEvent::new(
                AuditKind::ImageUpdate,
                Some(stack_name.to_owned()),
                format!(
                    "updated {} from {} to {}",
                    record.image,
                    previous_digest.as_deref().unwrap_or("none"),
                    record.digest
                ),
            ))?;
        }
        Ok(UpdateOutcome {
            stack: stack_name.to_owned(),
            previous_digest,
            digest: record.digest,
            changed,
            rolled_back,
        })
    }
}
