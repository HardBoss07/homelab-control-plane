use std::path::PathBuf;

use anyhow::{Context, Result, anyhow};
use hl_core::{PathLayout, atomic_write_secret};
use hl_secrets::{SecretsError, VaultIdentity};

/// Host path of the age identity, preferring systemd credentials like the daemon.
#[must_use]
pub fn identity_path(layout: &PathLayout) -> PathBuf {
    hl_secrets::identity_path(layout)
}

/// Returns true when the node already has a saved age identity.
#[must_use]
pub fn identity_exists(layout: &PathLayout) -> bool {
    identity_path(layout).is_file()
}

/// Host path of the plain `secrets/identity.key` file written by `save_identity`.
///
/// Service activation seals this file into the systemd credential store and
/// doctor verifies its `0600` mode, so both must target the plain path even
/// when `$CREDENTIALS_DIRECTORY` is provisioned. Loads use `identity_path`.
#[must_use]
pub fn plain_identity_path(layout: &PathLayout) -> PathBuf {
    layout.secrets_dir().join("identity.key")
}

/// Persists the master age identity atomically with secret permissions.
///
/// Writes always target the plain `secrets/identity.key` path because service
/// activation seals that file into the systemd credential store.
pub fn save_identity(layout: &PathLayout, identity: &VaultIdentity) -> Result<()> {
    layout.ensure_base_dirs()?;
    let secret = identity.secret_key();
    atomic_write_secret(&plain_identity_path(layout), secret.as_bytes())
        .context("failed to save the age identity")
}

/// Loads the saved age identity, failing with an actionable message.
///
/// A missing identity points at initialization, while an unreadable one
/// reports the effective user and the ownership fix instead of suggesting
/// the identity be regenerated.
pub fn load_identity(layout: &PathLayout) -> Result<VaultIdentity> {
    hl_secrets::load_identity(layout).map_err(|error| match error {
        SecretsError::Io { path, source } => anyhow!(
            "{}",
            crate::diagnostics::describe_secret_read_failure(&path, &source)
        ),
        SecretsError::InvalidIdentity(detail) => anyhow!("saved age identity is invalid: {detail}"),
        other => anyhow!("{}", other),
    })
}
