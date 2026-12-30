//! Shared root execution guard for mutating `hl-cli` commands.
//!
//! Root runs create files owned by `root:root` under `/srv/homelab`, which
//! blocks the `homelab` daemon and later unprivileged commands. Commands that
//! intentionally run as root (`init`, `bootstrap`, `wipe`) stay exempt.

use anyhow::{Result, anyhow};

use crate::cli::{CliCommand, SecretCommand};
use crate::prompts::Prompt;

/// Warning shown when a guarded command runs as root.
pub const ROOT_EUID_WARNING: &str = "Running as root (euid 0) would create root-owned files \
     under the control plane root. Re-run as the service account: \
     sudo -u homelab hl-cli <command>";

/// Extra operator guidance for `hl-cli backup` (see F-01).
pub const BACKUP_ROOT_GUIDANCE: &str = "Manual backups for container-owned data must run \
     through homelab-d (POST /api/backup or the web console) because this process does not \
     inherit the daemon's ambient CAP_DAC_READ_SEARCH capability.";

/// Pure UID guard: rejects root (uid 0) and accepts any other UID.
///
/// Kept free of process-state access so tests exercise both paths without
/// running as root.
pub fn check_not_root_uid(uid: u32) -> Result<()> {
    if uid == 0 {
        return Err(anyhow!(
            "refusing to run as root (euid 0); do not run this command as root, \
             re-run as the homelab user with: sudo -u homelab hl-cli"
        ));
    }
    Ok(())
}

/// Guard specification for one parsed CLI command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RootGuardSpec {
    pub command: &'static str,
    pub allow_root: bool,
    pub guidance: Option<&'static str>,
}

fn plain(command: &'static str) -> Option<RootGuardSpec> {
    Some(RootGuardSpec {
        command,
        allow_root: false,
        guidance: None,
    })
}

/// Classifies whether a command mutates state under the control plane root.
///
/// `None` covers read-only commands and commands intentionally run as root.
#[must_use]
pub fn guard_spec(command: &CliCommand) -> Option<RootGuardSpec> {
    match command {
        CliCommand::Add { allow_root } => Some(RootGuardSpec {
            command: "add",
            allow_root: *allow_root,
            guidance: None,
        }),
        CliCommand::Resume { .. } => plain("resume"),
        CliCommand::Discard => plain("discard"),
        CliCommand::Apply { .. } => plain("apply"),
        CliCommand::Rollback { .. } => plain("rollback"),
        CliCommand::RestoreBundle { .. } => plain("restore-bundle"),
        CliCommand::Secret { command } => match command {
            SecretCommand::Set { .. } => plain("secret set"),
            SecretCommand::Rotate => plain("secret rotate"),
            SecretCommand::List => None,
        },
        CliCommand::Backup => Some(RootGuardSpec {
            command: "backup",
            allow_root: false,
            guidance: Some(BACKUP_ROOT_GUIDANCE),
        }),
        CliCommand::Init
        | CliCommand::Status
        | CliCommand::Plan { .. }
        | CliCommand::Doctor { .. }
        | CliCommand::ExportBundle { .. }
        | CliCommand::Bootstrap { .. }
        | CliCommand::Wipe { .. } => None,
    }
}

/// Refuses root execution unless `allow_root` is set, with no extra guidance.
pub fn ensure_not_root(
    prompt: &mut dyn Prompt,
    command: &str,
    allow_root: bool,
    euid_is_root: impl Fn() -> bool,
) -> Result<()> {
    ensure_not_root_with_guidance(prompt, command, allow_root, euid_is_root, None)
}

/// Refuses root execution unless `allow_root` is set, appending optional
/// command-specific guidance to the error.
pub fn ensure_not_root_with_guidance(
    prompt: &mut dyn Prompt,
    command: &str,
    allow_root: bool,
    euid_is_root: impl Fn() -> bool,
    guidance: Option<&str>,
) -> Result<()> {
    if !euid_is_root() {
        return Ok(());
    }
    let command_line = format!("sudo -u homelab hl-cli {command}");
    prompt.message(&format!(
        "Running as root (euid 0) would create root-owned files under the control plane root. \
         Re-run as the service account: {command_line}"
    ))?;
    if allow_root {
        return Ok(());
    }
    let detail = match check_not_root_uid(0) {
        Ok(()) => String::new(),
        Err(error) => error.to_string(),
    };
    let hint = if command == "add" {
        " (or pass --allow-root to override this guard)"
    } else {
        ""
    };
    let extra = guidance.map_or_else(String::new, |text| format!("\n{text}"));
    Err(anyhow!("{detail} {command}{hint}{extra}"))
}
