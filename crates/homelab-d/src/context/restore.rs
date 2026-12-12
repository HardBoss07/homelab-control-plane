//! TOTP-approved per-stack restore: list, safety snapshot, stop, restore, restart.

use std::sync::Arc;

use hl_backup::SnapshotInfo;
use hl_core::PathLayout;

use super::DaemonContext;
use crate::audit::{AuditEvent, AuditKind};
use crate::error::{DaemonError, DaemonResult};
use crate::state::{DeploymentRecord, TriggerSource};

/// Result of one per-stack restore.
#[derive(Debug, Clone)]
pub struct RestoreOutcome {
    pub stack: String,
    pub snapshot: String,
    pub safety_tag: String,
    pub record: DeploymentRecord,
}

impl DaemonContext {
    /// Lists Restic snapshots available for a known stack.
    pub async fn list_stack_snapshots(&self, stack_name: &str) -> DaemonResult<Vec<SnapshotInfo>> {
        self.load_stack(stack_name).await?;
        let credentials = self.require_backup_credentials().await?;
        let runner = Arc::clone(&self.backup_runner);
        tokio::task::spawn_blocking(move || {
            hl_backup::list_snapshots(&credentials, runner.as_ref())
        })
        .await
        .map_err(|error| DaemonError::Task(error.to_string()))?
        .map_err(DaemonError::from)
    }

    /// Stops a stack, restores its data from a snapshot, and redeploys it.
    ///
    /// A tagged safety snapshot of the current stack data is taken first. The
    /// stack is stopped only after that snapshot succeeds.
    pub async fn restore_stack(
        &self,
        stack_name: &str,
        snapshot: Option<&str>,
        actor: &str,
    ) -> DaemonResult<RestoreOutcome> {
        let stack = self.load_stack(stack_name).await?;
        let credentials = self.require_backup_credentials().await?;
        let runner = Arc::clone(&self.backup_runner);
        let lock = self.stack_lock(stack_name).await;

        let safety_tag;
        let restored;
        {
            let _guard = lock.lock().await;
            safety_tag = run_blocking(
                Arc::clone(&runner),
                self.layout.clone(),
                stack_name.to_owned(),
                credentials.clone(),
                None,
                true,
            )
            .await?;
            self.deployer.stop(&self.layout, stack_name, &stack).await?;
            restored = run_blocking(
                Arc::clone(&runner),
                self.layout.clone(),
                stack_name.to_owned(),
                credentials,
                snapshot.map(str::to_owned),
                false,
            )
            .await?;
        }

        let record = self.deploy_stack(stack_name, TriggerSource::Manual).await?;
        self.audit.append(
            &AuditEvent::new(
                AuditKind::Restore,
                Some(stack_name.to_owned()),
                format!(
                    "restored snapshot {restored} after safety snapshot {safety_tag}; redeployed {}",
                    record.image
                ),
            )
            .with_actor(actor),
        )?;

        Ok(RestoreOutcome {
            stack: stack_name.to_owned(),
            snapshot: restored,
            safety_tag,
            record,
        })
    }
}

async fn run_blocking(
    runner: Arc<dyn hl_backup::CommandRunner>,
    layout: PathLayout,
    stack: String,
    credentials: hl_backup::BackupCredentials,
    snapshot: Option<String>,
    safety: bool,
) -> DaemonResult<String> {
    tokio::task::spawn_blocking(move || {
        if safety {
            hl_backup::safety_snapshot(&layout, &stack, &credentials, runner.as_ref())
        } else {
            hl_backup::restore_stack(
                &layout,
                &stack,
                &credentials,
                snapshot.as_deref(),
                runner.as_ref(),
            )
        }
    })
    .await
    .map_err(|error| DaemonError::Task(error.to_string()))?
    .map_err(DaemonError::from)
}
