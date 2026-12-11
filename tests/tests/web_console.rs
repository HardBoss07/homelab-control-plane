//! Operator console JSON endpoints: wizard sessions, logs, and TOTP rollback.

#[path = "web_console/common.rs"]
mod common;
#[path = "web_console/logs.rs"]
mod logs;
#[path = "web_console/rollback.rs"]
mod rollback;
#[path = "web_console/security.rs"]
mod security;
#[path = "web_console/sessions.rs"]
mod sessions;
#[path = "web_console/wizard.rs"]
mod wizard;
