//! Scheduled digest-pinned image updates evaluated on a one-minute tick.

use hl_core::UpdateMode;

use super::cron;
use crate::context::{DaemonContext, UpdateOutcome};
use crate::error::DaemonResult;
use crate::scheduler::SECONDS_PER_MINUTE;

/// Cadence of the scheduled update pass.
pub const UPDATE_TICK_SECS: u64 = SECONDS_PER_MINUTE;

/// Runs every due digest-pinned stack at most once per cron minute.
pub async fn update_pass(context: &DaemonContext) -> DaemonResult<Vec<UpdateOutcome>> {
    context.refresh_manifest().await;
    let now = context.clock().now_unix();
    let manifest = context.manifest_snapshot().await;
    let mut outcomes = Vec::new();

    for (name, stack) in &manifest.stacks {
        if stack.update.mode != UpdateMode::PinnedDigest {
            continue;
        }
        let Some(schedule) = stack.update.schedule.as_deref() else {
            continue;
        };
        if !cron::is_due(schedule, now) || !is_new_slot(context, name, now).await {
            continue;
        }
        if let Err(error) = context.mark_update(name, now).await {
            tracing::warn!(stack = name, %error, "failed to record scheduled update attempt");
            continue;
        }
        match context.update_stack(name).await {
            Ok(outcome) => outcomes.push(outcome),
            Err(error) => {
                tracing::warn!(stack = name, %error, "scheduled image update failed");
            }
        }
    }

    Ok(outcomes)
}

async fn is_new_slot(context: &DaemonContext, stack: &str, now: u64) -> bool {
    context
        .state_snapshot()
        .await
        .last_update(stack)
        .is_none_or(|last| last / SECONDS_PER_MINUTE != now / SECONDS_PER_MINUTE)
}
