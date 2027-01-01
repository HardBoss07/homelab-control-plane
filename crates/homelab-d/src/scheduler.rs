//! Background ingress reconciliation and scheduled Restic backups.

mod cloudflared;
mod cron;
mod run;
mod updates;

pub use cron::next_due_after;
pub use hl_ipc::ReconcileSummary;
pub use run::spawn;
pub use updates::update_pass;

use std::time::Duration;

use hl_backup::{
    BackupCredentials, BackupReport, SystemRunner, VerifyReport, run_backup, run_integrity_check,
};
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
    let interval = resolve_backup_interval(schedule);
    tracing::info!(
        %schedule,
        seconds = interval.as_secs(),
        "backup cadence resolved"
    );
    interval
}

fn resolve_backup_interval(schedule: &str) -> Duration {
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

/// Repairs local `dynamic.yml` drift and, when configured, Cloudflare state.
pub async fn reconcile_pass(context: &DaemonContext) -> DaemonResult<ReconcileSummary> {
    context.refresh_manifest().await;
    let manifest = context.manifest_snapshot().await;
    let (local_repaired, cloudflared_changed, runtime) = {
        let _ingress_guard = context.ingress_lock().lock().await;
        let local_repaired = hl_ingress::reconcile_local(context.layout(), &manifest)?;
        let runtime = context.cloudflare_snapshot(&manifest)?;
        let tunnel_id = runtime.as_ref().map(|runtime| runtime.tunnel_id.clone());
        let cloudflared_path = context.layout().cloudflared_config_path();
        let cloudflared_before = std::fs::read_to_string(&cloudflared_path).ok();
        hl_ingress::write_core_ingress(context.layout(), &manifest, tunnel_id.as_deref())?;
        let cloudflared_changed =
            cloudflared_before != std::fs::read_to_string(&cloudflared_path).ok();
        (local_repaired, cloudflared_changed, runtime)
    };
    if cloudflared_changed {
        // cloudflared does not reload a local --config file, so recreate the
        // container after an atomic rename is observed.
        cloudflared::reload(context, &manifest).await;
    }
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

    // An empty access_emails list leaves the admin console Access app without a
    // policy, and Cloudflare then denies every request to it (fail-closed). The
    // warning fires only on the transition so the reconcile loop does not repeat
    // it every tick. The webhook app bypasses Access and keeps working.
    if runtime.is_some()
        && context
            .note_access_emails_state(manifest.ingress.access_emails.is_empty())
            .await
    {
        tracing::warn!(
            "ingress.access_emails is empty: the Cloudflare Access admin console app has no policy and denies every request to https://{} until emails are configured; /webhooks stays reachable because it bypasses Access",
            manifest.ingress.admin_hostname(&manifest.node.domain)
        );
    }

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
    // Serialize against operator-triggered and pre-update backups so two
    // runs never race the staging directory purge.
    let _guard = context.backup_lock().lock().await;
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
