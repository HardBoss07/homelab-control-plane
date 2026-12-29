//! Credential-safe display and manual setup commands for Restic repositories.

use hl_core::{HOMELAB_USER, shell_quote};

const REDACTED: &str = "<redacted>";

/// Redacts userinfo credentials embedded in a Restic backend URI.
pub(super) fn redact_repository(repository: &str) -> String {
    let mut output = String::with_capacity(repository.len());
    let mut rest = repository;
    while let Some(index) = rest.find("://") {
        let boundary = index + 3;
        output.push_str(&rest[..boundary]);
        let after = &rest[boundary..];
        let authority_end = after
            .find(|character: char| {
                matches!(character, '/' | '?' | '#' | '"' | '\'') || character.is_ascii_whitespace()
            })
            .unwrap_or(after.len());
        let authority = &after[..authority_end];
        if let Some(at) = authority.rfind('@') {
            output.push_str(REDACTED);
            output.push('@');
            output.push_str(&authority[at + 1..]);
        } else {
            output.push_str(authority);
        }
        rest = &after[authority_end..];
    }
    output.push_str(rest);
    if output == repository
        && let Some((scheme, remainder)) = repository.split_once(':')
        && matches!(
            scheme.to_ascii_lowercase().as_str(),
            "s3" | "b2" | "rest" | "sftp" | "rclone" | "gs" | "azure"
        )
    {
        let path_start = remainder.find('/').unwrap_or(remainder.len());
        let authority = &remainder[..path_start];
        if let Some(at) = authority.rfind('@') {
            return format!("{scheme}:{REDACTED}@{}", &authority[at + 1..])
                + &remainder[path_start..];
        }
    }
    output
}

/// Builds the manual setup commands shown when `hl-cli` is not root.
pub(super) fn non_root_instructions(
    repository: &str,
    local: Option<&str>,
    initialized: bool,
) -> Vec<String> {
    let display = redact_repository(repository);
    let quoted = shell_quote(&display);
    if let Some(path) = local {
        let subcommand = if initialized { "snapshots" } else { "init" };
        return vec![
            format!("sudo RESTIC_REPOSITORY={quoted} restic {subcommand}"),
            format!(
                "sudo chown -R {HOMELAB_USER}:{HOMELAB_USER} {}",
                shell_quote(path)
            ),
        ];
    }
    vec![
        format!("sudo RESTIC_REPOSITORY={quoted} restic snapshots"),
        format!(
            "If the repository does not exist yet: sudo RESTIC_REPOSITORY={quoted} restic init"
        ),
    ]
}
