//! Actionable diagnostics for control plane secret file access failures.
//!
//! Doctor and secret loading distinguish a missing file from an unreadable
//! one: a missing file points at initialization, while a permission error
//! names the exact path, the effective user, and the fix command instead of
//! suggesting the identity be regenerated.

use std::fs;
use std::io::Error;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use hl_core::HOMELAB_USER;

/// Returns the effective user name of the current process, falling back to
/// the numeric effective uid when the account database is unreachable.
pub fn effective_user() -> String {
    let output = std::process::Command::new("id").arg("-un").output();
    if let Ok(output) = output
        && output.status.success()
    {
        return String::from_utf8_lossy(&output.stdout).trim().to_owned();
    }
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("Uid:"))
                .map(str::to_owned)
        })
        .and_then(|line| line.split_whitespace().nth(2).map(str::to_owned))
        .unwrap_or_else(|| "unknown".to_owned())
}

/// Describes why a secret file read failed and names the exact fix.
///
/// A missing file points at `hl-cli init` or `hl-cli bootstrap`. A permission
/// error never suggests regenerating the identity because the file already
/// exists; it reports the effective user, the underlying reason, the
/// root-ownership handoff command when the file is owned by root, and the
/// service-account re-check command.
pub fn describe_secret_read_failure(path: &Path, source: &Error) -> String {
    match source.kind() {
        std::io::ErrorKind::NotFound => format!(
            "{} does not exist; run `hl-cli init` or `hl-cli bootstrap` to create it",
            path.display()
        ),
        std::io::ErrorKind::PermissionDenied => {
            let user = effective_user();
            let mut detail = format!(
                "{} exists but user `{user}` cannot read it ({source})",
                path.display()
            );
            if fs::metadata(path).is_ok_and(|meta| meta.uid() == 0) {
                detail.push_str(&format!(
                    "; the file is owned by root, run `sudo chown {HOMELAB_USER}:{HOMELAB_USER} {}` \
                     to hand it to the service account",
                    path.display()
                ));
            }
            let subcommand = invoked_subcommand().unwrap_or_else(|| "doctor".to_owned());
            detail.push_str(&format!(
                "; re-run this command from the service account with `sudo -u {HOMELAB_USER} hl-cli {subcommand}`"
            ));
            detail
        }
        _ => format!("failed to read {}: {source}", path.display()),
    }
}

fn invoked_subcommand() -> Option<String> {
    const SUBCOMMANDS: &[&str] = &[
        "init",
        "add",
        "resume",
        "discard",
        "apply",
        "status",
        "plan",
        "rollback",
        "doctor",
        "restore-bundle",
        "secret",
        "backup",
        "export-bundle",
        "bootstrap",
        "wipe",
    ];
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--root" {
            let _ = args.next();
            continue;
        }
        if arg.starts_with("--root=") || arg.starts_with('-') {
            continue;
        }
        if SUBCOMMANDS.contains(&arg.as_str()) {
            return Some(arg);
        }
        return None;
    }
    None
}
