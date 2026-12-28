//! Restic repository preflight checks for node initialization and resume.

use std::path::{Component, Path, PathBuf};

use anyhow::{Result, bail};
use hl_backup::{BackupCredentials, CommandRunner, CommandSpec, SystemRunner, restic_base};
use hl_core::validation::{
    ResticRootIssue, validate_restic_repository, validate_restic_root_under,
};
use hl_core::{PathLayout, handoff_tree, shell_quote};
use zeroize::Zeroizing;

use crate::firewall::local_path;
use crate::host_checks::is_root;
use crate::prompts::Prompt;

/// Classifies a saved Restic repository before a resumed transaction continues.
pub fn preflight_saved_restic(
    layout: &PathLayout,
    repository: &str,
    allow_external_restic: bool,
) -> Result<()> {
    let Some(issue) = validate_restic_root_under(repository, layout.root()) else {
        return Ok(());
    };
    let expected = layout.root().join("backups");
    let suggested = suggested_restic_path(repository, &expected);
    if issue != ResticRootIssue::Relative && allow_external_restic {
        return Ok(());
    }
    match issue {
        ResticRootIssue::Relative => bail!(
            "Restic repository '{repository}' must be an absolute local path or a \
             supported remote URI; default suggestion: {}",
            expected.join("restic").display()
        ),
        ResticRootIssue::RootTypo => bail!(
            "Restic repository '{repository}' looks like a typo of the managed backup \
             root ({}); suggested path: {}; re-enter it or pass --allow-external-restic \
             to `hl-cli resume`",
            expected.display(),
            suggested.display()
        ),
        ResticRootIssue::OutsideRoot => bail!(
            "Restic repository '{repository}' is outside the managed backup root ({}); \
             suggested path: {}; pass --allow-external-restic to `hl-cli resume` to use it",
            expected.display(),
            suggested.display()
        ),
    }
}

/// Preflights a repository path before directories or systemd drop-ins exist.
pub fn preflight_restic_root(
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
    repository: &str,
    allow_external_restic: bool,
) -> Result<Option<String>> {
    let Some(issue) = validate_restic_root_under(repository, layout.root()) else {
        return Ok(Some(repository.to_owned()));
    };
    let expected = layout.root().join("backups");
    let default_repository = expected.join("restic");
    if issue == ResticRootIssue::Relative {
        let message = format!(
            "Restic repository '{repository}' must be an absolute path under {} \
             (for example {}) or a supported remote URI.",
            layout.root().display(),
            default_repository.display()
        );
        if !prompt.is_interactive() {
            bail!("{message}");
        }
        prompt.message(&message)?;
        return Ok(None);
    }
    if allow_external_restic {
        return Ok(Some(repository.to_owned()));
    }
    let suggested = suggested_restic_path(repository, &expected);
    let problem = match issue {
        ResticRootIssue::RootTypo => "looks like a typo",
        ResticRootIssue::OutsideRoot => "is outside the configured homelab root",
        ResticRootIssue::Relative => "is relative",
    };
    let warning = format!(
        "Warning: Restic repository '{repository}' {problem}. Expected homelab root: {} \
         (managed backup root: {}). Suggested corrected path: {}",
        layout.root().display(),
        expected.display(),
        suggested.display()
    );
    if !prompt.is_interactive() {
        bail!(
            "{warning}. Pass --allow-external-restic to `hl-cli resume` to accept the \
             entered path."
        );
    }
    prompt.message(&warning)?;
    let options = vec![
        format!("Use suggested path ({})", suggested.display()),
        "Enter a new Restic repository path".to_owned(),
        format!("Yes, intentionally use '{repository}'"),
    ];
    match prompt.select("Restic repository path", &options)? {
        0 => Ok(Some(suggested.to_string_lossy().into_owned())),
        1 => Ok(None),
        _ => Ok(Some(repository.to_owned())),
    }
}

/// Prompts for a Restic repository with structural and root preflight checks.
pub fn prompt_restic_repository(
    layout: &PathLayout,
    prompt: &mut dyn Prompt,
    allow_external_restic: bool,
) -> Result<String> {
    let default_repository = layout.root().join("backups").join("restic");
    let default_text = default_repository.to_string_lossy().into_owned();
    prompt.message(&format!(
        "Default Restic repository path: {} (edit or replace it; clear the field and press Enter to disable backups).",
        default_repository.display()
    ))?;
    loop {
        let candidate = prompt.prefilled_text(
            "Restic repository path or URI (clear to disable backups)",
            &default_text,
        )?;
        let candidate = candidate.trim();
        if candidate.is_empty() {
            return Ok(String::new());
        }
        if let Err(error) = validate_restic_repository(candidate) {
            let local_relative = validate_restic_root_under(candidate, layout.root())
                == Some(ResticRootIssue::Relative)
                && (!candidate.contains(':')
                    || candidate
                        .get(..6)
                        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("local:")));
            if local_relative {
                let _ = preflight_restic_root(layout, prompt, candidate, allow_external_restic)?;
            } else {
                prompt.message(&format!(
                    "Invalid Restic repository: {error}. Use an absolute local path \
                     or a local:, s3:, b2:, rest:, sftp:, rclone:, gs:, or azure: URI."
                ))?;
            }
            continue;
        }
        if let Some(repository) =
            preflight_restic_root(layout, prompt, candidate, allow_external_restic)?
        {
            return Ok(repository);
        }
    }
}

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
    let initialized = local
        .as_deref()
        .map(|path| Path::new(path).join("config").is_file())
        .unwrap_or(false);
    let command = restic_repo_command(repository, password.as_str(), initialized)?;
    let subcommand = if initialized { "snapshots" } else { "init" };
    if !is_root() {
        prompt.message(
            "Automated Restic setup requires root. Run the repository setup in a second \
             terminal; restic asks for the password, so it never appears on the command \
             line:",
        )?;
        prompt.message(&format!(
            "sudo RESTIC_REPOSITORY={} restic {subcommand}",
            shell_quote(repository)
        ))?;
        return Ok(());
    }
    let output = SystemRunner.run(&command)?;
    if !output.is_success() {
        let detail = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        bail!("restic {subcommand} failed for repository '{repository}': {detail}");
    }
    if let Some(path) = local.as_deref() {
        handoff_tree(Path::new(path))?;
    }
    let outcome = if initialized {
        "verified"
    } else {
        "initialized"
    };
    prompt.message(&format!("Restic repository {outcome} for '{repository}'."))?;
    Ok(())
}

fn suggested_restic_path(repository: &str, expected: &Path) -> PathBuf {
    let value = repository.trim();
    let value = match value.split_once(':') {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("local") => rest.trim(),
        _ => value,
    };
    let mut suggestion = expected.to_path_buf();
    let expected_depth = normal_segment_count(expected);
    let remaining = Path::new(value)
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => part.to_str().map(str::to_owned),
            _ => None,
        })
        .skip(expected_depth);
    for segment in remaining {
        suggestion.push(segment);
    }
    suggestion
}

fn normal_segment_count(path: &Path) -> usize {
    path.components()
        .filter(|component| matches!(component, Component::Normal(_)))
        .count()
}
