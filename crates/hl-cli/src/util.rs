use anyhow::{Result, anyhow};
use hl_core::{CoreError, Manifest, PathLayout};

pub use hl_ipc::now_unix;

/// Builds a unique session identifier from the clock and process id.
#[must_use]
pub fn new_session_id(prefix: &str) -> String {
    format!("{prefix}-{}-{}", now_unix(), std::process::id())
}

/// Returns true for `[A-Za-z_][A-Za-z0-9_]*` secret key names.
#[must_use]
pub fn valid_secret_key(key: &str) -> bool {
    hl_core::validation::is_valid_env_key(key)
}

/// Trims and validates a custom secret key name.
#[must_use]
pub fn parse_custom_secret_key(raw: &str) -> Option<String> {
    let key = raw.trim();
    if valid_secret_key(key) {
        Some(key.to_owned())
    } else {
        None
    }
}

/// Returns true for a local Restic path or a supported Restic backend URI.
#[must_use]
pub fn valid_restic_repository(repository: &str) -> bool {
    hl_core::validation::validate_restic_repository(repository).is_ok()
}

/// Reads and validates `config/homelab.toml`.
///
/// A missing manifest is reported with the `hl-cli init` hint. Parse and read
/// failures propagate unchanged so a corrupt manifest is never misreported
/// as missing.
pub fn read_manifest(layout: &PathLayout) -> Result<Manifest> {
    let path = layout.manifest_path();
    match hl_core::load_manifest(layout) {
        Ok(manifest) => Ok(manifest),
        Err(CoreError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            Err(anyhow!(
                "no manifest found at {}. Run `hl-cli init` first",
                path.display()
            ))
        }
        Err(source) => Err(source.into()),
    }
}
