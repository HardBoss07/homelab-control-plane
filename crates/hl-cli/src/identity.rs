use std::path::PathBuf;

use anyhow::{Context, Result};
use hl_core::{PathLayout, atomic_write_secret};
use hl_secrets::VaultIdentity;

/// Host path of the plaintext age identity saved with mode `0600`.
#[must_use]
pub fn identity_path(layout: &PathLayout) -> PathBuf {
    layout.secrets_dir().join("identity.key")
}

/// Returns true when the node already has a saved age identity.
#[must_use]
pub fn identity_exists(layout: &PathLayout) -> bool {
    identity_path(layout).is_file()
}

/// Persists the master age identity atomically with secret permissions.
pub fn save_identity(layout: &PathLayout, identity: &VaultIdentity) -> Result<()> {
    layout.ensure_base_dirs()?;
    let secret = identity.secret_key();
    atomic_write_secret(&identity_path(layout), secret.as_bytes())
        .context("failed to save the age identity")
}

/// Loads the saved age identity, failing with an actionable message when absent.
pub fn load_identity(layout: &PathLayout) -> Result<VaultIdentity> {
    let path = identity_path(layout);
    let text = std::fs::read_to_string(&path).with_context(|| {
        format!(
            "no age identity found at {}. Run `hl-cli init` or `hl-cli bootstrap` first",
            path.display()
        )
    })?;
    VaultIdentity::from_secret_key(&text).context("saved age identity is invalid")
}
