//! Guided CLI workflows driven by scripted terminal prompts.

#[path = "cli_workflow/activation.rs"]
mod activation;
#[path = "cli_workflow/add_root_guard.rs"]
mod add_root_guard;
#[path = "cli_workflow/backup_hook.rs"]
mod backup_hook;
#[path = "cli_workflow/common.rs"]
mod common;
#[path = "cli_workflow/contract.rs"]
mod contract;
#[path = "cli_workflow/doctor.rs"]
mod doctor;
#[path = "cli_workflow/doctor_diagnostics.rs"]
mod doctor_diagnostics;
#[path = "cli_workflow/doctor_host.rs"]
mod doctor_host;
#[path = "cli_workflow/firewall.rs"]
mod firewall;
#[path = "cli_workflow/flows.rs"]
mod flows;
#[path = "cli_workflow/health_summary.rs"]
mod health_summary;
#[path = "cli_workflow/ingress_sync.rs"]
mod ingress_sync;
#[path = "cli_workflow/init.rs"]
mod init;
#[path = "cli_workflow/init_cloudflare.rs"]
mod init_cloudflare;
#[path = "cli_workflow/init_followups.rs"]
mod init_followups;
#[path = "cli_workflow/lifecycle.rs"]
mod lifecycle;
#[path = "cli_workflow/master_key_backup.rs"]
mod master_key_backup;
#[path = "cli_workflow/prefill.rs"]
mod prefill;
#[path = "cli_workflow/preset_secrets.rs"]
mod preset_secrets;
#[path = "cli_workflow/restic_prehook.rs"]
mod restic_prehook;
#[path = "cli_workflow/restore.rs"]
mod restore;
#[path = "cli_workflow/root_guard.rs"]
mod root_guard;
#[path = "cli_workflow/secret_rotation.rs"]
mod secret_rotation;
#[path = "cli_workflow/secrets.rs"]
mod secrets;
#[path = "cli_workflow/validation.rs"]
mod validation;
