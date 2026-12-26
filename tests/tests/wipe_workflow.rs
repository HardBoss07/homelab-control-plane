//! `hl-cli wipe` planner, path guards, confirmations, and idempotency.

#[path = "wipe_workflow/cloudflare.rs"]
mod cloudflare;
#[path = "wipe_workflow/common.rs"]
mod common;
#[path = "wipe_workflow/guard.rs"]
mod guard;
#[path = "wipe_workflow/plan.rs"]
mod plan;
