//! Operator console JSON endpoints: wizard sessions, logs, and TOTP rollback.

#[path = "web_console/auth_concurrency.rs"]
mod auth_concurrency;
#[path = "web_console/auth_persistence.rs"]
mod auth_persistence;
#[path = "web_console/auth_persistence_recovery.rs"]
mod auth_persistence_recovery;
#[path = "web_console/auth_state.rs"]
mod auth_state;
#[path = "web_console/common.rs"]
mod common;
#[path = "web_console/journal.rs"]
mod journal;
#[path = "web_console/log_hardening.rs"]
mod log_hardening;
#[path = "web_console/log_snapshot_perf.rs"]
mod log_snapshot_perf;
#[path = "web_console/log_snapshot_utf8.rs"]
mod log_snapshot_utf8;
#[path = "web_console/log_stream_perf.rs"]
mod log_stream_perf;
#[path = "web_console/logs.rs"]
mod logs;
#[path = "web_console/parity.rs"]
mod parity;
#[path = "web_console/parity_secrets.rs"]
mod parity_secrets;
#[path = "web_console/restore.rs"]
mod restore;
#[path = "web_console/rollback.rs"]
mod rollback;
#[path = "web_console/security.rs"]
mod security;
#[path = "web_console/security_access.rs"]
mod security_access;
#[path = "web_console/security_ui.rs"]
mod security_ui;
#[path = "web_console/sessions.rs"]
mod sessions;
#[path = "web_console/stacks.rs"]
mod stacks;
#[path = "web_console/status.rs"]
mod status;
#[path = "web_console/update.rs"]
mod update;
#[path = "web_console/wizard.rs"]
mod wizard;
