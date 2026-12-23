//! Shared vault loading helpers for CLI commands.

use anyhow::{Context, Result, bail};
use hl_core::PathLayout;
use hl_secrets::{VaultData, VaultIdentity};

use crate::identity::load_identity;

/// Loads the vault when it exists and returns an empty vault otherwise.
///
/// A missing `vault.age` must not require an age identity, so the identity
/// load stays inside the existing-vault branch.
pub fn load_vault_optional(layout: &PathLayout) -> Result<VaultData> {
    let path = layout.vault_path();
    let metadata = match std::fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(VaultData::new());
        }
        Err(error) => {
            return Err(error).with_context(|| format!("failed to inspect {}", path.display()));
        }
    };
    if !metadata.file_type().is_file() {
        bail!("vault path {} is not a regular file", path.display());
    }
    let identity = load_identity(layout)?;
    Ok(hl_secrets::load_vault_or_default(layout, &identity)?)
}

/// Loads the vault with an already-loaded age identity.
pub fn load_vault_with_identity(
    layout: &PathLayout,
    identity: &VaultIdentity,
) -> Result<VaultData> {
    hl_secrets::load_vault_or_default(layout, identity).context("failed to decrypt the vault")
}
