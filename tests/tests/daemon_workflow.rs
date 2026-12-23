//! Daemon JSON state, append-only audit log, webhook HMAC, and local IPC behavior.

#[path = "daemon_workflow/backup_credentials.rs"]
mod backup_credentials;
#[path = "daemon_workflow/common.rs"]
mod common;
#[path = "daemon_workflow/deploy.rs"]
mod deploy;
#[path = "daemon_workflow/env_guard.rs"]
mod env_guard;
#[path = "daemon_workflow/git.rs"]
mod git;
#[path = "daemon_workflow/ipc.rs"]
mod ipc;
#[path = "daemon_workflow/net.rs"]
mod net;
#[path = "daemon_workflow/os_updates.rs"]
mod os_updates;
#[path = "daemon_workflow/persist.rs"]
mod persist;
#[path = "daemon_workflow/providers.rs"]
mod providers;
#[path = "daemon_workflow/refresh.rs"]
mod refresh;
#[path = "daemon_workflow/replay.rs"]
mod replay;
#[path = "daemon_workflow/rollback.rs"]
mod rollback;
#[path = "daemon_workflow/rollback_strategy.rs"]
mod rollback_strategy;
#[path = "daemon_workflow/state.rs"]
mod state;
#[path = "daemon_workflow/update.rs"]
mod update;
#[path = "daemon_workflow/update_schedule.rs"]
mod update_schedule;
#[path = "daemon_workflow/webhook.rs"]
mod webhook;
#[path = "daemon_workflow/webhook_ephemeral.rs"]
mod webhook_ephemeral;
