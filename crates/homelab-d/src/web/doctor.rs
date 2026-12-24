//! Host-filesystem and vault readiness checks for the web console.
//!
//! This endpoint covers the root layout, identity key, and vault decryption.
//! The full `hl-cli doctor` report also checks the daemon binary, loopback
//! `/healthz`, the internal console guard, and webhook reachability.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use hl_core::PathLayout;
use serde_json::{Value, json};

use super::{ApiError, WebState};
use crate::error::DaemonError;

pub(super) async fn run(State(state): State<Arc<WebState>>) -> Result<Json<Value>, ApiError> {
    let layout = state.layout().clone();
    let checks = tokio::task::spawn_blocking(move || {
        vec![
            check_root(&layout),
            check_identity(&layout),
            check_vault(&layout),
        ]
    })
    .await
    .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?;
    let healthy = checks.iter().all(|check| check["status"] == "pass");
    Ok(Json(json!({ "checks": checks, "healthy": healthy })))
}

/// One named check result serialized for the console.
fn check_json(name: &str, passed: bool, detail: String) -> Value {
    json!({
        "name": name,
        "status": if passed { "pass" } else { "fail" },
        "detail": detail,
    })
}

/// Checks that the standard directory tree exists and `secrets/` is mode `0700`.
fn check_root(layout: &PathLayout) -> Value {
    let required = [
        layout.config_dir(),
        layout.secrets_dir(),
        layout.runtime_dir(),
        layout.sources_dir(),
        layout.data_dir(),
        layout.staging_dir(),
    ];
    let missing: Vec<String> = required
        .iter()
        .filter(|path| !path.is_dir())
        .map(|path| path.display().to_string())
        .collect();
    if !missing.is_empty() {
        return check_json(
            "root layout",
            false,
            format!("missing directories: {}", missing.join(", ")),
        );
    }
    match mode_of(&layout.secrets_dir(), 0o700) {
        Ok(detail) => check_json("root layout", true, detail),
        Err(detail) => check_json("root layout", false, detail),
    }
}

/// Checks that the master identity file is a regular file, readable, and
/// carries mode `0600`. The link itself is inspected with `symlink_metadata`
/// so a substituted symlink is rejected before anything opens it.
fn check_identity(layout: &PathLayout) -> Value {
    let path = hl_secrets::identity_path(layout);
    match std::fs::symlink_metadata(&path) {
        Err(error) => check_json(
            "identity key",
            false,
            format!("{} is missing or unreadable ({error})", path.display()),
        ),
        Ok(meta) if meta.file_type().is_symlink() => check_json(
            "identity key",
            false,
            format!("{} is a symlink", path.display()),
        ),
        Ok(meta) if !meta.file_type().is_file() => check_json(
            "identity key",
            false,
            format!("{} is not a regular file", path.display()),
        ),
        Ok(meta) => {
            if std::fs::File::open(&path).is_err() {
                return check_json(
                    "identity key",
                    false,
                    format!("{} is unreadable", path.display()),
                );
            }
            // The mode verdict reuses the metadata inspected above, so the
            // identity path is not stat-ed a second time. Credential modes
            // are honored so systemd materialized credentials do not trip
            // a false positive.
            match identity_mode_verdict(&meta, &path) {
                Ok(detail) => check_json("identity key", true, detail),
                Err(detail) => check_json("identity key", false, detail),
            }
        }
    }
}

/// Checks that `vault.age` decrypts with the saved identity.
fn check_vault(layout: &PathLayout) -> Value {
    let opened = hl_secrets::load_identity(layout)
        .and_then(|identity| hl_secrets::load_vault(layout, &identity));
    match opened {
        Ok(data) => check_json(
            "vault decryption",
            true,
            format!("decrypted ({} admin keys)", data.admin.len()),
        ),
        Err(error) => check_json("vault decryption", false, error.to_string()),
    }
}

/// Reports whether a path carries the expected POSIX mode. Symlinks are
/// rejected because a link target can hide the real path permissions.
fn mode_of(path: &std::path::Path, expected: u32) -> Result<String, String> {
    let meta =
        std::fs::symlink_metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!("{} is a symlink", path.display()));
    }
    mode_verdict(&meta, path, expected)
}

/// Formats the mode verdict for metadata of an already inspected file.
fn mode_verdict(
    meta: &std::fs::Metadata,
    path: &std::path::Path,
    expected: u32,
) -> Result<String, String> {
    use std::os::unix::fs::PermissionsExt;
    let mode = meta.permissions().mode() & 0o777;
    if mode == expected {
        Ok(format!("{} has mode {mode:04o}", path.display()))
    } else {
        Err(format!(
            "{} has mode {mode:04o}, expected {expected:04o}",
            path.display()
        ))
    }
}

/// Returns true when `path` lives under a systemd credential directory.
///
/// `$CREDENTIALS_DIRECTORY` is set by systemd for units that load
/// credentials; `/run/credentials` covers the same layout when the variable
/// is not visible to the calling process.
fn is_credential_path(path: &std::path::Path) -> bool {
    if let Some(directory) = std::env::var_os("CREDENTIALS_DIRECTORY") {
        let directory = std::path::PathBuf::from(directory);
        if path.starts_with(&directory) {
            return true;
        }
    }
    path.starts_with("/run/credentials")
}

/// Formats the identity mode verdict, honoring systemd credential modes.
///
/// systemd materializes `LoadCredentialEncrypted` files as root-owned `0400`
/// or `0440`, so those modes pass under a credential directory. On-disk
/// identity keys require strict `0600`. Any mode readable outside its owner
/// is rejected everywhere.
fn identity_mode_verdict(
    meta: &std::fs::Metadata,
    path: &std::path::Path,
) -> Result<String, String> {
    use std::os::unix::fs::PermissionsExt;
    let mode = meta.permissions().mode() & 0o777;
    if mode & 0o007 != 0 {
        return Err(format!(
            "{} has mode {mode:04o}; identity keys must not be readable outside their owner",
            path.display()
        ));
    }
    if is_credential_path(path) {
        if mode == 0o400 || mode == 0o440 {
            return Ok(format!(
                "{} has systemd credential mode {mode:04o}",
                path.display()
            ));
        }
        return Err(format!(
            "{} has mode {mode:04o}, expected 0400 or 0440 in a credential directory",
            path.display()
        ));
    }
    if mode == 0o600 {
        return Ok(format!("{} has mode {mode:04o}", path.display()));
    }
    Err(format!(
        "{} has mode {mode:04o}, expected 0600",
        path.display()
    ))
}
