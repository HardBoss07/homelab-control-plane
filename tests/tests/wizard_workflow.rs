//! Crash-safe wizard state machine behavior.

#[path = "wizard_workflow/add_stack.rs"]
mod add_stack;
#[path = "wizard_workflow/common.rs"]
mod common;
#[path = "wizard_workflow/gates.rs"]
mod gates;
#[path = "wizard_workflow/init.rs"]
mod init;
#[path = "wizard_workflow/journal.rs"]
mod journal;
#[path = "wizard_workflow/prerequisites.rs"]
mod prerequisites;
#[path = "wizard_workflow/temp_credentials.rs"]
mod temp_credentials;
#[path = "wizard_workflow/totp.rs"]
mod totp;
#[path = "wizard_workflow/tunnel.rs"]
mod tunnel;
