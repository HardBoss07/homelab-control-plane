use anyhow::{Context, Result};
use hl_core::{Manifest, PathLayout};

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

/// Returns true for a local Restic path or a supported Restic backend URI.
#[must_use]
pub fn valid_restic_repository(repository: &str) -> bool {
    hl_core::validation::validate_restic_repository(repository).is_ok()
}

/// Reads and validates `config/homelab.toml`.
pub fn read_manifest(layout: &PathLayout) -> Result<Manifest> {
    let path = layout.manifest_path();
    hl_core::load_manifest(layout).with_context(|| {
        format!(
            "no manifest found at {}. Run `hl-cli init` first",
            path.display()
        )
    })
}
