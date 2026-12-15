use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use hl_core::{Manifest, PathLayout};

/// Returns the current Unix timestamp in seconds.
#[must_use]
pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

/// Builds a unique session identifier from the clock and process id.
#[must_use]
pub fn new_session_id(prefix: &str) -> String {
    format!("{prefix}-{}-{}", now_unix(), std::process::id())
}

/// Returns true for `[A-Za-z_][A-Za-z0-9_]*` secret key names.
#[must_use]
pub fn valid_secret_key(key: &str) -> bool {
    let mut chars = key.chars();
    chars
        .next()
        .is_some_and(|first| first == '_' || first.is_ascii_alphabetic())
        && chars.all(|character| character == '_' || character.is_ascii_alphanumeric())
}

/// Returns true for a local Restic path or a supported Restic backend URI.
#[must_use]
pub fn valid_restic_repository(repository: &str) -> bool {
    let value = repository.trim();
    if value.is_empty() {
        return false;
    }
    const BACKENDS: [&str; 8] = ["local", "s3", "b2", "rest", "sftp", "rclone", "gs", "azure"];
    if let Some((scheme, _)) = value.split_once(':')
        && !scheme.contains('/')
        && !scheme.contains('\\')
    {
        return BACKENDS.contains(&scheme.to_ascii_lowercase().as_str());
    }
    value.starts_with('/')
        || value.starts_with("./")
        || value.starts_with("../")
        || value.starts_with("~/")
}

/// Reads and validates `config/homelab.toml`.
pub fn read_manifest(layout: &PathLayout) -> Result<Manifest> {
    let path = layout.manifest_path();
    let text = std::fs::read_to_string(&path).with_context(|| {
        format!(
            "no manifest found at {}. Run `hl-cli init` first",
            path.display()
        )
    })?;
    Manifest::from_toml_str(&text).context("homelab.toml is invalid")
}
