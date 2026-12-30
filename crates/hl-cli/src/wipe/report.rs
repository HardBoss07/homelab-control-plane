//! Human-readable wipe plan and result rendering.

use hl_core::terminal_config::{BADGE_FAIL, RULE_WIDTH, Role, paint, rule, stdout_color_enabled};

use crate::prompts::Prompt;

use super::error::WipeError;
use super::exec::WipeReport;
use super::model::{WipeOptions, WipePlan};

/// Prints the irreversible warning and every planned action.
pub fn print_plan(
    prompt: &mut dyn Prompt,
    plan: &WipePlan,
    options: &WipeOptions,
) -> Result<(), WipeError> {
    prompt.message(rule(RULE_WIDTH).as_str())?;
    prompt.message("WARNING: IRREVERSIBLE WIPE")?;
    prompt.message(
        "This removes the control plane configuration, secrets, runtime state, data \
         directories, the homelab-d unit, and the core-ingress containers.",
    )?;
    prompt.message(
        "If you need recovery data, export it first:\n  \
         sudo -u homelab hl-cli export-bundle --output /tmp/homelab-recovery.age",
    )?;
    prompt.message(rule(RULE_WIDTH).as_str())?;
    prompt.message(&format!("Wipe plan for {}", plan.root.display()))?;
    prompt.message(&format!(
        "Confirmation phrase: {}",
        plan.confirmation_phrase
    ))?;

    prompt.message("\nPreserved:")?;
    for item in &plan.preserved_items {
        prompt.message(&format!("  keep  {}", item.label))?;
    }

    prompt.message("\nSystemd actions:")?;
    for action in &plan.systemd_actions {
        prompt.message(&format!("  {}", action.label()))?;
    }

    if !plan.credential_files.is_empty() {
        prompt.message("\nCredential files:")?;
        for path in &plan.credential_files {
            prompt.message(&format!("  remove {}", path.display()))?;
        }
    }

    prompt.message("\nDocker stacks:")?;
    if plan.docker_stacks.is_empty() {
        prompt.message("  none discovered")?;
    }
    for stack in &plan.docker_stacks {
        prompt.message(&format!("  down  {} ({:?})", stack.project, stack.origin))?;
        for file in &stack.files {
            prompt.message(&format!("        file {}", file.display()))?;
        }
        for container in &stack.containers {
            prompt.message(&format!("        container {container}"))?;
        }
    }
    prompt.message(&format!(
        "  network {}: {} ({})",
        plan.network.name,
        if plan.network.remove {
            "remove"
        } else {
            "keep"
        },
        plan.network.reason
    ))?;

    prompt.message("\nPaths to delete:")?;
    if plan.paths_to_delete.is_empty() {
        prompt.message("  none present")?;
    }
    for path in &plan.paths_to_delete {
        prompt.message(&format!("  remove {}", path.display()))?;
    }

    prompt.message("\nExternal resources NOT deleted:")?;
    for warning in &plan.external_warnings {
        prompt.message(&format!("  - {warning}"))?;
    }

    if options.dry_run {
        prompt.message("\nDry run: no changes were made.")?;
    }
    Ok(())
}

/// Prints the execution result and the next operator step.
pub fn print_report(prompt: &mut dyn Prompt, report: &WipeReport) -> Result<(), WipeError> {
    if report.dry_run {
        return Ok(());
    }
    prompt.message(&format!(
        "\nWipe result: {} action(s) performed, {} already absent, {} failed.",
        report.performed.len(),
        report.skipped.len(),
        report.failures.len()
    ))?;
    let badge = paint(Role::Fail, BADGE_FAIL, stdout_color_enabled(false));
    for failure in &report.failures {
        prompt.message(&format!("  {badge} {failure}"))?;
    }
    if let Some(cloudflare) = &report.cloudflare {
        prompt.message("\nCloudflare cleanup:")?;
        for line in &cloudflare.removed {
            prompt.message(&format!("  removed {line}"))?;
        }
        for line in &cloudflare.skipped {
            prompt.message(&format!("  skipped {line}"))?;
        }
        for line in &cloudflare.notes {
            prompt.message(&format!("  {line}"))?;
        }
        for failure in &cloudflare.failures {
            prompt.message(&format!("  {badge} {failure}"))?;
        }
        if !cloudflare.failures.is_empty() {
            prompt.message(
                "Cloudflare cleanup was incomplete; remove the remaining resources in the Cloudflare dashboard or API.",
            )?;
        }
    }
    if report.failures.is_empty() {
        prompt.message(
            "Wipe complete. Run `sudo hl-cli init` to initialize a fresh node; \
             scripts/install.sh does not need to run again.",
        )?;
    } else {
        prompt.message(
            "Wipe finished with failures. Fix the messages above and re-run wipe; \
             the command is idempotent.",
        )?;
    }
    Ok(())
}
