//! Perpetual scheduler loop wiring reconciliation, backups, and updates.

use std::sync::Arc;
use std::time::Duration;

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
            _ = update_tick.tick() => {
                if let Err(error) = update_pass(&context).await {
                    tracing::warn!(%error, "scheduled image update pass failed");
                }
            }
        }
    }
}
