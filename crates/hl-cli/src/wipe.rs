//! Built-in wipe: plan and remove a control plane installation.
//!
//! A wipe stops and removes the daemon, its unit, sealed credentials, tracked
//! Compose stacks, the shared proxy network when detached, and the state
//! directories under the control plane root. It preserves the installed
//! binaries, the `homelab` user and group, and `<root>/deploy/`, so
//! `sudo hl-cli init` works directly afterwards.

mod cloudflare;
mod discovery;
mod error;
mod exec;
mod host;
mod model;
mod paths;
mod plan;
mod report;

pub use cloudflare::{CloudflareCleanupReport, cleanup_layout, cleanup_with_client};
pub use error::WipeError;
pub use exec::{OpOutcome, OpResult, WipeHost, WipeReport, execute, validate_confirmation};
pub use host::SystemHost;
pub use model::{
    DEFAULT_CONFIRMATION_PHRASE, DockerStack, INSTALLED_UNIT, ManagedProject, NetworkPlan,
    PRESERVED_BINARIES, PreservedItem, PreservedKind, RUNTIME_STATE_DIR, SEALED_CREDENTIAL,
    STATE_SUBDIRS, StackOrigin, SystemdAction, UNIT_DROPIN_DIR, UNIT_NAME, WipeOptions, WipePlan,
};
pub use paths::{validate_delete_target, validate_plan_paths, validate_root};
pub use plan::build_plan;
pub use report::{print_plan, print_report};

use hl_core::PathLayout;

use crate::prompts::Prompt;

/// Plans, confirms, and executes a wipe against the given host.
///
/// The command layer performs the root check. This function is directly
/// testable with a recording [`WipeHost`] and an isolated temporary root.
pub async fn run(
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
    mut options: WipeOptions,
    host: &mut dyn WipeHost,
) -> Result<WipeReport, WipeError> {
    let plan = build_plan(layout, &options, host)?;
    print_plan(prompt, &plan, &options)?;

    if options.dry_run {
        return execute(&plan, &options, host);
    }

    let mut cleanup_cloudflare = options.delete_cloudflare;
    if options.confirm.is_none() {
        if options.acknowledged {
            return Err(WipeError::MissingConfirmation);
        }
        if !prompt.is_interactive() {
            return Err(WipeError::NonInteractive);
        }
        let typed = prompt.text(
            &format!("Type exactly '{}' to continue", plan.confirmation_phrase),
            None,
        )?;
        if typed.trim() != plan.confirmation_phrase {
            return Err(WipeError::ConfirmationMismatch {
                expected: plan.confirmation_phrase.clone(),
            });
        }
        options.confirm = Some(typed);
        if !cleanup_cloudflare {
            cleanup_cloudflare = prompt.confirm_default(
                "Also delete the Cloudflare Tunnel, DNS CNAMEs pointing to the tunnel, and \
                 'homelab-' Access applications using the vault credentials? (default: No)",
                false,
            )?;
        }
        let acknowledged = prompt.confirm_default(
            "FINAL WARNING: there is no going back. Delete everything listed above?",
            false,
        )?;
        if !acknowledged {
            return Err(WipeError::Cancelled);
        }
        options.acknowledged = true;
    }

    let report = if cleanup_cloudflare {
        prompt.message(
            "Deleting Cloudflare Tunnel, DNS CNAMEs pointing to the tunnel, and 'homelab-' \
             Access applications before removing local secrets.",
        )?;
        let cloudflare = cleanup_layout(layout).await;
        let mut local = execute(&plan, &options, host)?;
        local.cloudflare = Some(cloudflare);
        local
    } else {
        execute(&plan, &options, host)?
    };
    print_report(prompt, &report)?;
    Ok(report)
}
