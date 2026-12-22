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

/// Checks that the master identity file is readable and carries mode `0600`.
fn check_identity(layout: &PathLayout) -> Value {
    let path = hl_secrets::identity_path(layout);
    if std::fs::File::open(&path).is_err() {
        return check_json(
            "identity key",
            false,
            format!("{} is missing or unreadable", path.display()),
        );
    }
    match mode_of(&path, 0o600) {
        Ok(detail) => check_json("identity key", true, detail),
        Err(detail) => check_json("identity key", false, detail),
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

/// Reports whether a path carries the expected POSIX mode.
fn mode_of(path: &std::path::Path, expected: u32) -> Result<String, String> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(path)
        .map_err(|error| format!("{}: {error}", path.display()))?
        .permissions()
        .mode()
        & 0o777;
    if mode == expected {
        Ok(format!("{} has mode {mode:04o}", path.display()))
    } else {
        Err(format!(
            "{} has mode {mode:04o}, expected {expected:04o}",
            path.display()
        ))
    }
}
