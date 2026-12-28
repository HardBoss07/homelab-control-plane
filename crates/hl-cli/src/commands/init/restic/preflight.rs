//! Restic repository preflight checks and interactive prompts.

use anyhow::{Result, bail};
use hl_core::PathLayout;
use hl_core::validation::{
    ResticRootIssue, validate_restic_repository, validate_restic_root_under,
};

use crate::prompts::Prompt;

use super::display::redact_repository;
use super::suggest::suggested_restic_path;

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
    let display = redact_repository(repository);
    if issue != ResticRootIssue::Relative && allow_external_restic {
        return Ok(());
    }
    match issue {
        ResticRootIssue::Relative => bail!(
            "Restic repository '{display}' must be an absolute local path or a \
             supported remote URI; default suggestion: {}",
            expected.join("restic").display()
        ),
        ResticRootIssue::RootTypo => bail!(
            "Restic repository '{display}' looks like a typo of the managed backup \
             root ({}); suggested path: {}; re-enter it or pass --allow-external-restic \
             to `hl-cli resume`",
            expected.display(),
            suggested.display()
        ),
        ResticRootIssue::OutsideRoot => bail!(
            "Restic repository '{display}' is outside the managed backup root ({}); \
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
    let display = redact_repository(repository);
    if issue == ResticRootIssue::Relative {
        let message = format!(
            "Restic repository '{display}' must be an absolute path under {} \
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
        "Warning: Restic repository '{display}' {problem}. Expected homelab root: {} \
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
        format!("Yes, intentionally use '{display}'"),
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
