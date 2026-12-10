//! Background ingress reconciliation and scheduled Restic backups.

use std::sync::Arc;
use std::time::Duration;

use hl_backup::{BackupCredentials, BackupReport, SystemRunner, run_backup};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::audit::{AuditEvent, AuditKind};
use crate::clock::now_unix;
use crate::context::DaemonContext;
use crate::error::{DaemonError, DaemonResult};

/// Summary of one ingress reconciliation pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReconcileSummary {
    pub local_repaired: bool,
    pub tunnel_rules: usize,
    pub dns_changes: usize,
    pub access_policies: usize,
}

/// Repairs local `dynamic.yml` drift and, when configured, Cloudflare state.
pub async fn reconcile_pass(context: &DaemonContext) -> DaemonResult<ReconcileSummary> {
    context.refresh_manifest().await;
    let manifest = context.manifest_snapshot().await;
    let local_repaired = hl_ingress::reconcile_local(context.layout(), &manifest)?;
    if local_repaired {
        context.audit().append(&AuditEvent::new(
            AuditKind::DriftRepair,
            None,
            "rewrote runtime/traefik/dynamic.yml",
        ))?;
    }

    let mut summary = ReconcileSummary {
        local_repaired,
        ..ReconcileSummary::default()
    };

    if let Some(runtime) = context.cloudflare() {
        let report = hl_ingress::reconcile(&runtime.client, &manifest, &runtime.tunnel_id).await?;
        summary.tunnel_rules = report.tunnel_rules;
        summary.dns_changes = report.dns_changes.len();
        summary.access_policies = report.access_policies;

        if summary.dns_changes > 0 {
            context.audit().append(&AuditEvent::new(
                AuditKind::DriftRepair,
                None,
                format!("applied {} Cloudflare DNS change(s)", summary.dns_changes),
            ))?;
        }
    }

    context.mark_reconcile(now_unix()).await?;
    Ok(summary)
}

/// Runs a blocking Restic backup on the Tokio blocking pool.
pub async fn backup_pass(
    context: &DaemonContext,
    repository: String,
    password: Zeroizing<String>,
) -> DaemonResult<BackupReport> {
    let credentials = BackupCredentials::new(repository, password.as_str().to_owned())?;
    let layout = context.layout().clone();
    let manifest = context.manifest_snapshot().await;

    let report = tokio::task::spawn_blocking(move || {
        run_backup(&layout, &manifest, &credentials, &SystemRunner)
    })
    .await
    .map_err(|error| DaemonError::Task(error.to_string()))??;

    context.audit().append(&AuditEvent::new(
        AuditKind::Backup,
        None,
        format!(
            "backup completed for {} hooked stack(s)",
            report.stacks_hooked.len()
        ),
    ))?;
    context.mark_backup(now_unix()).await?;
    Ok(report)
}

/// Spawns the perpetual scheduler loop.
pub fn spawn(context: Arc<DaemonContext>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(run_loop(context))
}

async fn run_loop(context: Arc<DaemonContext>) {
    let reconcile_secs = context
        .manifest_snapshot()
        .await
        .ingress
        .reconcile_interval_secs
        .max(1);
    let mut reconcile_tick = tokio::time::interval(Duration::from_secs(reconcile_secs));
    reconcile_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    let backup_interval = context.backup_interval();
    let mut backup_tick = tokio::time::interval_at(
        tokio::time::Instant::now() + backup_interval,
        backup_interval,
    );
    backup_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            _ = reconcile_tick.tick() => {
                if let Err(error) = reconcile_pass(&context).await {
                    tracing::warn!(%error, "ingress reconciliation failed");
                }
            }
            _ = backup_tick.tick() => {
                if let Some(credentials) = context.backup_credentials() {
                    let repository = credentials.repository.clone();
                    let password = Zeroizing::new(credentials.password.as_str().to_owned());
                    if let Err(error) = backup_pass(&context, repository, password).await {
                        tracing::warn!(%error, "scheduled backup failed");
                    }
                }
            }
        }
    }
}
