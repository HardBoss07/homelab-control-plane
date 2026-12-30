//! Guided command line interface for node initialization, stack onboarding, and recovery.

pub mod cli;
pub mod commands;
pub mod diagnostics;
pub mod error;
pub mod firewall;
pub mod host_checks;
pub mod identity;
pub mod prompts;
pub mod rmem;
pub mod root_guard;
pub mod service_activation;
pub mod util;
pub mod wipe;
pub mod wizard;

use anyhow::Result;
use hl_core::PathLayout;

use crate::cli::{Cli, CliCommand};
use crate::prompts::Prompt;

/// Executes one parsed CLI command against a control plane root.
pub async fn dispatch(cli: Cli, layout: PathLayout, prompt: &mut dyn Prompt) -> Result<()> {
    if let Some(spec) = root_guard::guard_spec(&cli.command) {
        root_guard::ensure_not_root_with_guidance(
            prompt,
            spec.command,
            spec.allow_root,
            hl_core::host::process_is_root,
            spec.guidance,
        )?;
    }
    match cli.command {
        CliCommand::Init => commands::init::run(&layout, prompt).await,
        CliCommand::Add { .. } => commands::add::run(&layout, prompt).await,
        CliCommand::Resume {
            allow_external_restic,
        } => commands::session::resume(&layout, prompt, allow_external_restic).await,
        CliCommand::Discard => commands::session::discard(&layout, prompt),
        CliCommand::Apply { no_start } => {
            commands::apply::run_apply(&layout, prompt, no_start).await
        }
        CliCommand::Status => commands::apply::run_status(&layout, prompt).await,
        CliCommand::Plan {
            json,
            detailed_exitcode,
        } => {
            let code = commands::plan::run(&layout, json, detailed_exitcode).await?;
            if code != 0 {
                std::process::exit(code);
            }
            Ok(())
        }
        CliCommand::Rollback { stack, no_start } => {
            commands::apply::run_rollback(&layout, prompt, &stack, no_start).await
        }
        CliCommand::Doctor {
            webhook_test,
            webhook_addr,
            health_addr,
            internal_addr,
        } => commands::doctor::run(
            &layout,
            &commands::doctor::DoctorOptions {
                health_addr,
                internal_addr,
                webhook_addr,
                webhook_test,
            },
        ),
        CliCommand::RestoreBundle {
            bundle,
            passphrase_file,
            totp_file,
            identity_file,
        } => commands::restore::run(
            &layout,
            prompt,
            &commands::restore::RestoreInputs {
                bundle,
                passphrase_file,
                totp_file,
                identity_file,
            },
        ),
        CliCommand::Secret { command } => commands::secret::run(&layout, prompt, &command),
        CliCommand::Backup => commands::backup::run_backup_command(&layout, prompt),
        CliCommand::ExportBundle { output } => {
            commands::backup::export_bundle(&layout, prompt, &output)
        }
        CliCommand::Bootstrap { bundle, snapshot } => {
            commands::backup::bootstrap(&layout, prompt, &bundle, snapshot.as_deref()).await
        }
        CliCommand::Wipe {
            dry_run,
            include_volumes,
            delete_cloudflare,
            confirm,
            i_know_there_is_no_undo,
        } => {
            commands::wipe::run(
                &layout,
                prompt,
                wipe::WipeOptions {
                    dry_run,
                    include_volumes,
                    delete_cloudflare,
                    confirm,
                    acknowledged: i_know_there_is_no_undo,
                },
            )
            .await
        }
    }
}
