//! Perpetual scheduler loop wiring reconciliation, backups, and updates.

use std::sync::Arc;
use std::time::Duration;

use super::cron;
use super::updates::UPDATE_TICK_SECS;
use super::{SECONDS_PER_WEEK, backup_pass, reconcile_pass, update_pass, verify_pass};
use crate::context::DaemonContext;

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

    let (mut backup_deadline, mut last_backup_slot) = next_backup_deadline(&context, None).await;

    let verify_interval = Duration::from_secs(SECONDS_PER_WEEK);
    let mut verify_tick = tokio::time::interval_at(
        tokio::time::Instant::now() + verify_interval,
        verify_interval,
    );
    verify_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    let update_interval = Duration::from_secs(UPDATE_TICK_SECS);
    let mut update_tick = tokio::time::interval_at(
        tokio::time::Instant::now() + update_interval,
        update_interval,
    );
    update_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            _ = reconcile_tick.tick() => {
                if let Err(error) = reconcile_pass(&context).await {
                    tracing::warn!(%error, "ingress reconciliation failed");
                }
            }
            _ = tokio::time::sleep_until(backup_deadline) => {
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
                let previous = last_backup_slot.take();
                let (deadline, slot) = next_backup_deadline(&context, previous).await;
                last_backup_slot = slot;
                backup_deadline = deadline;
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
            _ = update_tick.tick() => {
                if let Err(error) = update_pass(&context).await {
                    tracing::warn!(%error, "scheduled image update pass failed");
                }
            }
        }
    }
}

/// Computes the next backup deadline from the manifest's UTC cron schedule.
///
/// Returns the deadline instant and the matched cron slot when a schedule is
/// active, or the configured fallback interval when the schedule is absent or
/// unrecognized.
async fn next_backup_deadline(
    context: &DaemonContext,
    previous_slot: Option<u64>,
) -> (tokio::time::Instant, Option<u64>) {
    let manifest = context.manifest_snapshot().await;
    let now = context.clock().now_unix();
    if let Some(schedule) = manifest
        .backup
        .as_ref()
        .map(|backup| backup.schedule.as_str())
    {
        let after = previous_slot.map_or(now, |slot| now.max(slot));
        if let Some(next) = cron::next_due_after(schedule, after) {
            let delay = Duration::from_secs(next.saturating_sub(now).max(1));
            return (tokio::time::Instant::now() + delay, Some(next));
        }
        tracing::warn!(%schedule, "unrecognized backup schedule; using fallback cadence");
    }
    let delay = context.backup_interval();
    (tokio::time::Instant::now() + delay, None)
}
