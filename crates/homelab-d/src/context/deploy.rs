//! Deployment, post-deploy health gating, and automatic or operator rollback.

use std::time::Duration;

use hl_core::{BuildMode, StackConfig};

use super::{DaemonContext, env};
use crate::audit::{AuditEvent, AuditKind};
use crate::clock::now_unix;
use crate::deploy::{DeployOutcome, pinned_image};
use crate::error::{DaemonError, DaemonResult};
use crate::health::HealthStatus;
use crate::state::{DeploymentRecord, TriggerSource};

/// Delay between health probes inside the window.
pub const HEALTH_POLL: Duration = Duration::from_secs(5);

impl DaemonContext {
    /// Deploys one stack, persists the record, and appends an audit event.
    ///
    /// The previous deployment is persisted before the new one starts so a
    /// failed health gate can revert to it, even across a daemon restart.
    pub async fn deploy_stack(
        &self,
        stack_name: &str,
        trigger: TriggerSource,
    ) -> DaemonResult<DeploymentRecord> {
        let lock = self.stack_lock(stack_name).await;
        let _guard = lock.lock().await;
        let stack = self.load_stack(stack_name).await?;
        let _env_guard = self.with_vault_value(|vault| {
            env::materialize_guarded(&self.layout, stack_name, &stack, Some(vault))
        })??;

        let prior = {
            let state = self.state.lock().await;
            state.current(stack_name).cloned()
        };
        if let Some(prior) = &prior {
            let mut state = self.state.lock().await;
            state.set_rollback_target(stack_name, prior.clone());
            state.save(&self.layout)?;
        }

        let outcome: DeployOutcome = self
            .deployer
            .deploy(&self.layout, stack_name, &stack)
            .await?;
        let record = DeploymentRecord {
            image: outcome.image,
            digest: outcome.digest,
            timestamp: now_unix(),
            trigger,
        };
        {
            let mut state = self.state.lock().await;
            state.record_deployment(stack_name, record.clone());
            state.save(&self.layout)?;
        }

        let health = self.wait_for_health(stack_name, &stack).await?;
        if health.healthy {
            let mut state = self.state.lock().await;
            if state.take_rollback_target(stack_name).is_some() {
                state.save(&self.layout)?;
            }
            drop(state);
            self.audit.append(&AuditEvent::new(
                audit_kind(trigger),
                Some(stack_name.to_owned()),
                format!("deployed {} digest {}", record.image, record.digest),
            ))?;
            return Ok(record);
        }

        let target = {
            let mut state = self.state.lock().await;
            let target = state.take_rollback_target(stack_name);
            state.save(&self.layout)?;
            target
        };
        self.revert_after_failure(stack_name, &stack, target, &health)
            .await
    }

    /// Reverts a stack to its previous recorded image after an operator request.
    pub async fn rollback_stack(
        &self,
        stack_name: &str,
        actor: &str,
    ) -> DaemonResult<DeploymentRecord> {
        let lock = self.stack_lock(stack_name).await;
        let _guard = lock.lock().await;
        let stack = self.load_stack(stack_name).await?;
        let target = {
            let state = self.state.lock().await;
            state
                .rollback_target(stack_name)
                .or_else(|| state.previous_record(stack_name))
                .cloned()
        }
        .ok_or_else(|| {
            DaemonError::Ipc(format!(
                "stack '{stack_name}' has no previous deployment to roll back to"
            ))
        })?;

        let _env_guard = self.with_vault_value(|vault| {
            env::materialize_guarded(&self.layout, stack_name, &stack, Some(vault))
        })??;
        let record = self.redeploy(stack_name, &stack, &target).await?;
        self.audit.append(
            &AuditEvent::new(
                AuditKind::Rollback,
                Some(stack_name.to_owned()),
                format!(
                    "manual rollback to {} digest {}",
                    record.image, record.digest
                ),
            )
            .with_actor(actor),
        )?;
        Ok(record)
    }

    pub(super) async fn load_stack(&self, stack_name: &str) -> DaemonResult<StackConfig> {
        self.refresh_manifest().await;
        self.manifest
            .read()
            .await
            .stacks
            .get(stack_name)
            .cloned()
            .ok_or_else(|| DaemonError::UnknownStack(stack_name.to_owned()))
    }

    /// Probes health until it passes or the window closes without a passing probe.
    async fn wait_for_health(
        &self,
        stack_name: &str,
        stack: &StackConfig,
    ) -> DaemonResult<HealthStatus> {
        let deadline = self
            .clock
            .now_unix()
            .saturating_add(stack.update.health_timeout_secs.max(HEALTH_POLL.as_secs()));
        loop {
            let health = self
                .deployer
                .health(&self.layout, stack_name, stack)
                .await?;
            if health.healthy || self.clock.now_unix() >= deadline {
                return Ok(health);
            }
            self.clock.sleep(HEALTH_POLL).await;
        }
    }

    async fn revert_after_failure(
        &self,
        stack_name: &str,
        stack: &StackConfig,
        target: Option<DeploymentRecord>,
        health: &HealthStatus,
    ) -> DaemonResult<DeploymentRecord> {
        let Some(target) = target else {
            self.audit.append(&AuditEvent::new(
                AuditKind::AutoRollback,
                Some(stack_name.to_owned()),
                format!(
                    "health gate failed ({}); no previous deployment",
                    health.detail
                ),
            ))?;
            return self.current_record(stack_name).await;
        };

        let record = self.redeploy(stack_name, stack, &target).await?;
        self.audit.append(&AuditEvent::new(
            AuditKind::AutoRollback,
            Some(stack_name.to_owned()),
            format!(
                "health gate failed ({}); reverted to {} digest {}",
                health.detail, record.image, record.digest
            ),
        ))?;
        Ok(record)
    }

    async fn redeploy(
        &self,
        stack_name: &str,
        stack: &StackConfig,
        target: &DeploymentRecord,
    ) -> DaemonResult<DeploymentRecord> {
        let outcome = if matches!(stack.build_mode, BuildMode::Local) {
            self.deployer
                .deploy_commit(&self.layout, stack_name, stack, &target.digest)
                .await?
        } else {
            let mut reverted_stack = stack.clone();
            reverted_stack.image = Some(pinned_image(target));
            self.deployer
                .deploy(&self.layout, stack_name, &reverted_stack)
                .await?
        };
        let record = DeploymentRecord {
            image: outcome.image,
            digest: outcome.digest,
            timestamp: now_unix(),
            trigger: TriggerSource::Rollback,
        };
        let mut state = self.state.lock().await;
        state.record_deployment(stack_name, record.clone());
        state.take_rollback_target(stack_name);
        state.save(&self.layout)?;
        Ok(record)
    }

    async fn current_record(&self, stack_name: &str) -> DaemonResult<DeploymentRecord> {
        let state = self.state.lock().await;
        state.current(stack_name).cloned().ok_or_else(|| {
            DaemonError::Ipc(format!("stack '{stack_name}' has no recorded deployment"))
        })
    }
}

const fn audit_kind(trigger: TriggerSource) -> AuditKind {
    match trigger {
        TriggerSource::Webhook => AuditKind::WebhookDeploy,
        TriggerSource::Rollback => AuditKind::Rollback,
        TriggerSource::Manual | TriggerSource::Scheduler => AuditKind::Reconcile,
    }
}
