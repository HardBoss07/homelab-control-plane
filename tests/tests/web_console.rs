//! Operator console JSON endpoints: wizard sessions, logs, and TOTP rollback.

#[path = "web_console/auth_state.rs"]
mod auth_state;
#[path = "web_console/common.rs"]
mod common;
#[path = "web_console/journal.rs"]
mod journal;
#[path = "web_console/logs.rs"]
mod logs;
#[path = "web_console/restore.rs"]
mod restore;
#[path = "web_console/rollback.rs"]
mod rollback;
#[path = "web_console/security.rs"]
mod security;
#[path = "web_console/sessions.rs"]
mod sessions;
#[path = "web_console/status.rs"]
mod status;
#[path = "web_console/update.rs"]
mod update;
#[path = "web_console/wizard.rs"]
mod wizard;
