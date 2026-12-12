//! Background ingress reconciliation and scheduled Restic backups.

use std::sync::Arc;
use std::time::Duration;

use hl_backup::{
    BackupCredentials, BackupReport, SystemRunner, VerifyReport, run_backup, run_integrity_check,
};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::audit::{AuditEvent, AuditKind};
use crate::clock::now_unix;
use crate::context::DaemonContext;
use crate::error::{DaemonError, DaemonResult};

/// Seconds in one minute.
pub const SECONDS_PER_MINUTE: u64 = 60;
/// Seconds in one hour.
pub const SECONDS_PER_HOUR: u64 = 3_600;
/// Seconds in one day.
pub const SECONDS_PER_DAY: u64 = 86_400;
/// Seconds in one week.
pub const SECONDS_PER_WEEK: u64 = 604_800;
/// Fallback backup cadence when the cron schedule is unrecognized.
pub const FALLBACK_BACKUP_INTERVAL_SECS: u64 = 6 * SECONDS_PER_HOUR;

/// Derives a scheduler interval from the manifest's five-field cron expression.
///
/// Supports the common daily, weekly, hourly, and per-minute shapes. Unrecognized
/// expressions fall back to the previous six-hour cadence with a warning.
#[must_use]
pub fn backup_interval(schedule: &str) -> Duration {
    let fields: Vec<&str> = schedule.split_whitespace().collect();
    if fields.len() != 5 {
        tracing::warn!(%schedule, "unrecognized backup schedule; using 6h cadence");
        return Duration::from_secs(FALLBACK_BACKUP_INTERVAL_SECS);
    }
    let day_month_weekday = &fields[2..];
    if day_month_weekday.iter().all(|field| *field == "*") {
        return interval_from_minute_hour(schedule, fields[0], fields[1]);
    }
    if fields[2] == "*" && fields[3] == "*" {
        return Duration::from_secs(SECONDS_PER_WEEK);
    }
    unrecognized(schedule)
}

fn interval_from_minute_hour(schedule: &str, minute: &str, hour: &str) -> Duration {
    if hour == "*" {
        if minute == "*" {
            return Duration::from_secs(SECONDS_PER_MINUTE);
        }
        if minute.starts_with("*/") {
            return match step_count(minute) {
                Some(step) => Duration::from_secs(step * SECONDS_PER_MINUTE),
                None => return unrecognized(schedule),
            };
        }
        return Duration::from_secs(SECONDS_PER_HOUR);
    }
    if minute != "*" && !minute.starts_with("*/") {
        if hour.starts_with("*/") {
            return match step_count(hour) {
                Some(step) => Duration::from_secs(step * SECONDS_PER_HOUR),
                None => return unrecognized(schedule),
            };
        }
        return Duration::from_secs(SECONDS_PER_DAY);
    }
    unrecognized(schedule)
}

fn step_count(field: &str) -> Option<u64> {
    field
        .strip_prefix("*/")?
        .parse::<u64>()
        .ok()
        .filter(|step| *step > 0)
}

fn unrecognized(schedule: &str) -> Duration {
    tracing::warn!(%schedule, "unrecognized backup schedule; using 6h cadence");
    Duration::from_secs(FALLBACK_BACKUP_INTERVAL_SECS)
}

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
    let runtime = context.cloudflare_snapshot(&manifest)?;
    let tunnel_id = runtime.as_ref().map(|runtime| runtime.tunnel_id.clone());
    hl_ingress::write_core_ingress(context.layout(), &manifest, tunnel_id.as_deref())?;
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

    if let Some(runtime) = runtime {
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

/// Runs a blocking weekly Restic integrity check and records the outcome.
pub async fn verify_pass(
    context: &DaemonContext,
    repository: String,
    password: Zeroizing<String>,
) -> DaemonResult<VerifyReport> {
    let credentials = BackupCredentials::new(repository, password.as_str().to_owned())?;
    let report =
        tokio::task::spawn_blocking(move || run_integrity_check(&credentials, &SystemRunner))
            .await
            .map_err(|error| DaemonError::Task(error.to_string()))??;
    context.audit().append(&AuditEvent::new(
        AuditKind::IntegrityCheck,
        None,
        format!("restic check verified {} snapshot(s)", report.snapshots),
    ))?;
    context.mark_verify(now_unix(), report.snapshots).await?;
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

    let verify_interval = Duration::from_secs(SECONDS_PER_WEEK);
    let mut verify_tick = tokio::time::interval_at(
        tokio::time::Instant::now() + verify_interval,
        verify_interval,
    );
    verify_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            _ = reconcile_tick.tick() => {
                if let Err(error) = reconcile_pass(&context).await {
                    tracing::warn!(%error, "ingress reconciliation failed");
                }
            }
            _ = backup_tick.tick() => {
                match context.backup_credentials_now().await {
                    Ok(Some(credentials)) => {
                        let repository = credentials.repository;
                        let password = credentials.password;
                        if let Err(error) = backup_pass(&context, repository, password).await {
                            tracing::warn!(%error, "scheduled backup failed");
                        }
                    }
                    Ok(None) => {}
                    Err(error) => tracing::warn!(%error, "failed to load backup credentials"),
                }
            }
            _ = verify_tick.tick() => {
                match context.backup_credentials_now().await {
                    Ok(Some(credentials)) => {
                        let repository = credentials.repository;
                        let password = credentials.password;
                        if let Err(error) = verify_pass(&context, repository, password).await {
                            tracing::warn!(%error, "scheduled integrity check failed");
                        }
                    }
                    Ok(None) => {}
                    Err(error) => tracing::warn!(%error, "failed to load backup credentials"),
                }
            }
        }
    }
}
