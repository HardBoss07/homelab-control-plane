//! Firewall prerequisites and Restic host preparation for `hl-cli`.
//!
//! The decision logic is pure so it can be unit tested without touching the
//! live `ufw` firewall or the host filesystem. Only the small probe and apply
//! helpers shell out to the host.

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result};
use hl_core::atomic_write_unmanaged;

use crate::host_checks::is_root;
use crate::prompts::Prompt;

pub mod ufw;
pub use ufw::{
    BRIDGE_GATEWAY, BRIDGE_POOL, FirewallStatus, MESH_INTERFACE, WEBHOOK_PORT, console_allowed,
    console_rule, internal_console_allowed, internal_console_rule, missing_rules, parse_status,
    rule_summary, ufw_installed, ufw_status, webhook_allowed, webhook_rule,
};

/// Managed root that systemd already grants write access to.
pub const MANAGED_ROOT: &str = "/srv/homelab";
/// Drop-in that grants `homelab-d` Restic write access outside the root.
pub const RESTIC_DROPIN: &str = "/etc/systemd/system/homelab-d.service.d/restic-path.conf";

/// Returns the local filesystem path a Restic target writes to, if any.
#[must_use]
pub fn local_path(repository: &str) -> Option<String> {
    let trimmed = repository.trim();
    if let Some(rest) = trimmed.strip_prefix("local:") {
        let path = rest.trim();
        return path.starts_with('/').then(|| path.to_owned());
    }
    trimmed.starts_with('/').then(|| trimmed.to_owned())
}

/// Returns true when a Restic target needs a systemd write-access drop-in.
#[must_use]
pub fn needs_dropin(repository: &str) -> bool {
    local_path(repository).is_some_and(|path| !Path::new(&path).starts_with(MANAGED_ROOT))
}

/// Renders the systemd drop-in that grants Restic write access.
#[must_use]
pub fn dropin_content(path: &str) -> String {
    format!("[Service]\nReadWritePaths={path}\n")
}

/// Returns true when the Restic systemd drop-in is installed on this host.
#[must_use]
pub fn dropin_installed() -> bool {
    Path::new(RESTIC_DROPIN).is_file()
}

/// Commands that create and chown a Restic repository directory.
#[must_use]
pub fn prepare_commands(path: &str) -> Vec<String> {
    let quoted = shell_quote(path);
    vec![
        format!("install -d -m 0700 {quoted}"),
        format!("chown homelab:homelab {quoted}"),
    ]
}

fn shell_quote(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len() + 2);
    quoted.push('\'');
    for ch in value.chars() {
        if ch == '\'' {
            quoted.push_str("'\\''");
        } else {
            quoted.push(ch);
        }
    }
    quoted.push('\'');
    quoted
}

fn run_program(program: &str, args: &[&str]) -> Result<()> {
    let status = Command::new(program)
        .args(args)
        .status()
        .with_context(|| format!("failed to run {program}"))?;
    if !status.success() {
        anyhow::bail!("command '{program}' failed with {status}");
    }
    Ok(())
}

fn run_sh(command: &str) -> Result<()> {
    let status = Command::new("sh")
        .args(["-c", command])
        .status()
        .with_context(|| format!("failed to run {command}"))?;
    if !status.success() {
        anyhow::bail!("command '{command}' failed with {status}");
    }
    Ok(())
}

fn create_dir(path: &str) -> Result<()> {
    run_program("install", &["-d", "-m", "0700", path])?;
    run_program("chown", &["homelab:homelab", path])?;
    Ok(())
}

fn write_dropin(path: &str) -> Result<()> {
    // The drop-in lives outside the homelab root and must stay owned by the
    // creating user; systemd reads it as root, so no service handoff applies.
    atomic_write_unmanaged(Path::new(RESTIC_DROPIN), dropin_content(path).as_bytes())
        .map_err(|source| anyhow::anyhow!("failed to write {RESTIC_DROPIN}: {source}"))
}

/// Offers to add the missing firewall rules, or prints them for manual use.
pub fn offer_rules(prompt: &mut dyn Prompt) -> Result<()> {
    if !ufw_installed() {
        prompt.message("ufw is not installed; skipping the firewall prerequisite check.")?;
        return Ok(());
    }
    let Some(status) = ufw_status()? else {
        prompt.message("ufw status is unreadable; run these commands to protect the node:")?;
        for rule in [console_rule(), internal_console_rule(), webhook_rule()] {
            prompt.message(&format!("Rule: {}", rule_summary(&rule)))?;
            prompt.message(&format!("sudo {rule}"))?;
        }
        return Ok(());
    };
    if !status.active {
        prompt.message("ufw is installed but inactive; skipping the firewall check.")?;
        return Ok(());
    }
    let missing = missing_rules(&status);
    if missing.is_empty() {
        prompt.message("Firewall rules for the console and webhook are already in place.")?;
        return Ok(());
    }
    for rule in &missing {
        prompt.message(&format!("Missing firewall rule: {}", rule_summary(rule)))?;
    }
    if is_root() {
        if prompt.confirm("Add the missing firewall rules now?")? {
            for rule in &missing {
                run_sh(rule)?;
                prompt.message(&format!("Added firewall rule: {}", rule_summary(rule)))?;
            }
        } else {
            prompt.message("Skipped. Run the rules above manually to apply them.")?;
        }
    } else {
        prompt.message("Run these commands manually to apply them:")?;
        for rule in &missing {
            prompt.message(&format!("Rule: {}", rule_summary(rule)))?;
            prompt.message(&format!("sudo {rule}"))?;
        }
    }
    Ok(())
}

/// Prepares a Restic repository directory and, when needed, a systemd drop-in.
pub fn prepare_restic(prompt: &mut dyn Prompt, repository: &str) -> Result<()> {
    let Some(path) = local_path(repository) else {
        return Ok(());
    };
    if is_root() {
        create_dir(&path)?;
        if needs_dropin(repository) {
            write_dropin(&path)?;
            prompt.message(&format!(
                "Installed {RESTIC_DROPIN}; homelab-d picks it up after the daemon-reload \
                 during service activation."
            ))?;
        }
        prompt.message(&format!(
            "Prepared {path} (0700, homelab:homelab) for Restic."
        ))?;
    } else {
        prompt.message("Create the Restic repository directory with:")?;
        for command in prepare_commands(&path) {
            prompt.message(&format!("sudo {command}"))?;
        }
        if needs_dropin(repository) {
            prompt.message(&format!(
                "{path} is outside {MANAGED_ROOT}; install a systemd drop-in granting \
                 ReadWritePaths and reload systemd so homelab-d can write it."
            ))?;
        }
    }
    Ok(())
}
