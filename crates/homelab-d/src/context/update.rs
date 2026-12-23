//! Digest-pinned image updates with optional pre-update backup and rollback.

use hl_core::UpdateMode;
use hl_ipc::UpdateOutcome;

use super::DaemonContext;
use crate::audit::{AuditEvent, AuditKind};
use crate::error::{DaemonError, DaemonResult};
use crate::state::TriggerSource;

impl DaemonContext {
    /// Validates that a stack exists and uses `pinned_digest` updates.
    pub async fn validate_update_target(&self, stack_name: &str) -> DaemonResult<()> {
        let stack = self.load_stack(stack_name).await?;
        require_pinned_digest(&stack, stack_name)
    }

    /// Pulls and redeploys one `pinned_digest` stack.
    ///
    /// Records the previous digest before the new one starts, optionally runs a
    /// Restic backup first, and relies on the deploy health gate to revert when
    /// the new image fails its policy timeout.
    pub async fn update_stack(&self, stack_name: &str, actor: &str) -> DaemonResult<UpdateOutcome> {
        let stack = self.load_stack(stack_name).await?;
        require_pinned_digest(&stack, stack_name)?;

        let previous_digest = {
            let state = self.state.lock().await;
            state
                .current(stack_name)
                .map(|record| record.digest.clone())
        };

        if stack.update.pre_update_backup
            && let Some(credentials) = self.backup_credentials_now().await?
        {
            // backup_pass takes the shared backup lock, so this pre-update
            // backup serializes with operator and scheduled backup runs.
            crate::scheduler::backup_pass(self, credentials.repository, credentials.password)
                .await?;
        }

        let record = self
            .deploy_stack(stack_name, TriggerSource::Scheduler)
            .await?;
        let changed = previous_digest.as_deref() != Some(record.digest.as_str());
        let rolled_back = record.trigger == TriggerSource::Rollback;
        if changed {
            self.audit.append(
                &AuditEvent::new(
                    AuditKind::ImageUpdate,
                    Some(stack_name.to_owned()),
                    format!(
                        "updated {} from {} to {}",
                        record.image,
                        previous_digest.as_deref().unwrap_or("none"),
                        record.digest
                    ),
                )
                .with_actor(actor),
            )?;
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

fn require_pinned_digest(stack: &hl_core::StackConfig, stack_name: &str) -> DaemonResult<()> {
    if stack.update.mode != UpdateMode::PinnedDigest {
        return Err(DaemonError::Ipc(format!(
            "stack '{stack_name}' is not configured for pinned_digest updates"
        )));
    }
    Ok(())
}
