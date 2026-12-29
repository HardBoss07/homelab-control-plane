//! Restic repository preflight checks for node initialization and resume.

use std::path::Path;

use anyhow::{Result, bail};
use hl_backup::{BackupCredentials, CommandRunner, CommandSpec, SystemRunner, restic_base};
use hl_core::handoff_tree;
use zeroize::Zeroizing;

use crate::firewall::local_path;
use crate::host_checks::is_root;
use crate::prompts::Prompt;

mod display;
mod preflight;
mod suggest;

use display::{non_root_instructions, redact_repository};

pub use preflight::{preflight_restic_root, preflight_saved_restic, prompt_restic_repository};

/// Prompts for the Restic password twice and rejects empty or mismatched entries.
pub fn confirm_restic_password(prompt: &mut dyn Prompt) -> Result<Zeroizing<String>> {
    for _ in 0..3 {
        let password = prompt.password("Restic repository password (input hidden)")?;
        let confirmation = prompt.password("Confirm Restic repository password (input hidden)")?;
        if password.is_empty() {
            prompt.message("The Restic password is empty; enter a non-empty password.")?;
            continue;
        }
        if password.as_str() != confirmation.as_str() {
            prompt.message("The two entries do not match; enter the password twice again.")?;
            continue;
        }
        return Ok(password);
    }
    bail!("Restic password confirmation failed three times; re-run `hl-cli init` to continue")
}

/// Builds the restic command; the password reaches restic via the child environment only.
pub fn restic_repo_command(
    repository: &str,
    password: &str,
    initialized: bool,
) -> Result<CommandSpec> {
    let credentials = BackupCredentials::new(repository, password)?;
    Ok(restic_base(&credentials).arg(if initialized { "snapshots" } else { "init" }))
}

/// Initializes or verifies the Restic repository so the wizard never journals a bad password.
pub fn init_restic_repo(
    prompt: &mut dyn Prompt,
    repository: &str,
    password: &Zeroizing<String>,
) -> Result<()> {
    let local = local_path(repository);
    let local_initialized = local
        .as_deref()
        .map(|path| Path::new(path).join("config").is_file());
    let display = redact_repository(repository);
    if !is_root() {
        prompt.message(
            "Automated Restic setup requires root. Run the repository setup in a second \
             terminal; restic asks for the password, so it never appears on the command \
             line:",
        )?;
        for instruction in non_root_instructions(
            repository,
            local.as_deref(),
            local_initialized.unwrap_or(false),
        ) {
            prompt.message(&instruction)?;
        }
        return Ok(());
    }

    let mut initialized = local_initialized;
    let mut probed = false;
    if initialized.is_none() {
        let probe = restic_repo_command(repository, password.as_str(), true)?;
        let output = SystemRunner.run(&probe)?;
        if output.is_success() {
            initialized = Some(true);
            probed = true;
        } else if output.status == 10 {
            initialized = Some(false);
        } else {
            let detail = sanitized_detail(&output.stderr, repository, &display);
            bail!("restic snapshots failed for repository '{display}': {detail}");
        }
    }
    let initialized = initialized.unwrap_or(false);
    let subcommand = if initialized { "snapshots" } else { "init" };
    if !probed {
        let command = restic_repo_command(repository, password.as_str(), initialized)?;
        let output = SystemRunner.run(&command)?;
        if !output.is_success() {
            let detail = sanitized_detail(&output.stderr, repository, &display);
            bail!("restic {subcommand} failed for repository '{display}': {detail}");
        }
    }
    if let Some(path) = local.as_deref() {
        handoff_tree(Path::new(path))?;
    }
    let outcome = if initialized {
        "verified"
    } else {
        "initialized"
    };
    prompt.message(&format!("Restic repository {outcome} for '{display}'."))?;
    Ok(())
}

fn sanitized_detail(stderr: &[u8], repository: &str, display: &str) -> String {
    let replaced = String::from_utf8_lossy(stderr)
        .trim()
        .replace(repository, display);
    let mut sanitized = redact_repository(&replaced);
    let mut secrets = userinfo_secrets(repository);
    secrets.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
    for secret in secrets {
        if !secret.is_empty() {
            sanitized = sanitized.replace(&secret, "<redacted>");
        }
    }
    sanitized
}

fn userinfo_secrets(repository: &str) -> Vec<String> {
    let authority = if let Some((_, rest)) = repository.split_once("://") {
        rest.split(['/', '?', '#']).next().unwrap_or(rest)
    } else if let Some((scheme, rest)) = repository.split_once(':') {
        if !matches!(
            scheme.to_ascii_lowercase().as_str(),
            "s3" | "b2" | "rest" | "sftp" | "rclone" | "gs" | "azure"
        ) {
            return Vec::new();
        }
        rest.split('/').next().unwrap_or(rest)
    } else {
        return Vec::new();
    };
    let Some(userinfo) = authority.rfind('@').map(|at| &authority[..at]) else {
        return Vec::new();
    };
    let mut secrets = vec![userinfo.to_owned()];
    if let Some((_, password)) = userinfo.split_once(':')
        && !password.is_empty()
    {
        secrets.push(password.to_owned());
    }
    secrets
}
