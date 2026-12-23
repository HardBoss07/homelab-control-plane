//! Server-generated admin credentials and Restic host-prep guidance.
//!
//! The daemon runs unprivileged (`User=homelab`, `ProtectSystem=strict`,
//! `NoNewPrivileges=true`), so it cannot create Restic repository directories
//! or install systemd drop-ins the way `hl-cli` does with sudo. The
//! AdminCredentials step reveals the generated secrets through sanitized
//! details; the pair is created once per session and re-shown on every
//! re-render until commit, abort, or idle expiry. The console also surfaces
//! the exact host commands the operator must run for a local repository path.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::clock::now_unix;
use crate::web::{ApiError, WebState};

/// Systemd drop-in that grants `homelab-d` Restic write access outside the
/// managed root, mirroring `hl-cli` firewall::RESTIC_DROPIN.
const RESTIC_DROPIN: &str = "/etc/systemd/system/homelab-d.service.d/restic-path.conf";

/// Builds the sanitized AdminCredentials step details: the generated secrets
/// plus the Restic host-prep boundary note.
pub(super) async fn describe_admin_details(state: &WebState, id: &str) -> Result<Value, ApiError> {
    let secrets = state
        .admin_secrets
        .lock()
        .await
        .get_or_create(id, now_unix());
    let root = state.layout().root().display().to_string();
    Ok(json!({
        "web_api_token": secrets.web_api_token.to_string(),
        "github_webhook_secret": secrets.webhook_secret.to_string(),
        "restic_host_prep": {
            "note": "homelab-d runs unprivileged and cannot create a Restic repository directory or install a systemd drop-in. For a local repository path, run the host preparation commands before the first backup; a missing-password reply lists the exact commands for your path.",
            "managed_root": root,
            "dropin_path": RESTIC_DROPIN,
        },
    }))
}

/// Builds the 400 error for a repository set without its password,
/// mirroring the unprivileged `prepare_restic` branch of `hl-cli`.
pub(super) fn missing_password(repository: &str, root: &Path) -> ApiError {
    match local_path(repository) {
        Some(path) => {
            let mut message = String::from(
                "Restic repository password is required. homelab-d runs unprivileged and cannot prepare the repository. Run these commands on the host first:",
            );
            for command in prepare_commands(&path) {
                message.push_str("\nsudo ");
                message.push_str(&command);
            }
            if needs_dropin(&path, root) {
                message.push_str(&format!(
                    "\n{path} is outside {}; grant ReadWritePaths through the systemd drop-in {} and reload systemd so homelab-d can write it.",
                    root.display(),
                    RESTIC_DROPIN
                ));
            }
            ApiError::bad_request(message)
        }
        None => ApiError::bad_request("Restic repository password is required."),
    }
}

/// Returns the local filesystem path a Restic target writes to, if any.
/// Mirrors `hl-cli` firewall::local_path.
fn local_path(repository: &str) -> Option<String> {
    let trimmed = repository.trim();
    if let Some(rest) = trimmed.strip_prefix("local:") {
        let path = rest.trim();
        return path.starts_with('/').then(|| path.to_owned());
    }
    trimmed.starts_with('/').then(|| trimmed.to_owned())
}

/// Returns true when a local Restic path needs a systemd write-access
/// drop-in. Mirrors `hl-cli` firewall::needs_dropin.
fn needs_dropin(path: &str, root: &Path) -> bool {
    !lexical_path(Path::new(path)).starts_with(lexical_path(root))
}

/// Resolves `.` and `..` components lexically so paths cannot escape `root`
/// while still spelling a `root` prefix.
fn lexical_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            other => normalized.push(other.as_os_str()),
        }
    }
    normalized
}

/// Commands that create and chown a Restic repository directory. Mirrors
/// `hl-cli` firewall::prepare_commands.
fn prepare_commands(path: &str) -> Vec<String> {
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
