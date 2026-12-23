//! Guided CLI workflows driven by scripted terminal prompts.

#[path = "cli_workflow/activation.rs"]
mod activation;
#[path = "cli_workflow/common.rs"]
mod common;
#[path = "cli_workflow/contract.rs"]
mod contract;
#[path = "cli_workflow/doctor.rs"]
mod doctor;
#[path = "cli_workflow/firewall.rs"]
mod firewall;
#[path = "cli_workflow/flows.rs"]
mod flows;
#[path = "cli_workflow/init.rs"]
mod init;
#[path = "cli_workflow/lifecycle.rs"]
mod lifecycle;
#[path = "cli_workflow/master_key_backup.rs"]
mod master_key_backup;
#[path = "cli_workflow/prefill.rs"]
mod prefill;
#[path = "cli_workflow/preset_secrets.rs"]
mod preset_secrets;
#[path = "cli_workflow/restore.rs"]
mod restore;
#[path = "cli_workflow/secrets.rs"]
mod secrets;
#[path = "cli_workflow/validation.rs"]
mod validation;
