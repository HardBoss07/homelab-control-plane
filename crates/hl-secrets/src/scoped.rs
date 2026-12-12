//! Per-operation vault access so plaintext credentials are never cached.

use std::path::PathBuf;

use hl_core::PathLayout;
use zeroize::Zeroizing;

use crate::error::{SecretsError, SecretsResult};
use crate::vault::{VaultIdentity, load_vault};
use crate::vault_model::VaultData;

/// Credential name delivered by systemd `LoadCredentialEncrypted`.
pub const CREDENTIAL_NAME: &str = "age-identity";

/// Resolves the master identity file, preferring systemd credentials.
#[must_use]
pub fn identity_path(layout: &PathLayout) -> PathBuf {
    if let Some(directory) = std::env::var_os("CREDENTIALS_DIRECTORY") {
        let candidate = PathBuf::from(directory).join(CREDENTIAL_NAME);
        if candidate.is_file() {
            return candidate;
        }
    }
    layout.secrets_dir().join("identity.key")
}

/// Loads and parses the master identity into zeroizing memory for one operation.
pub fn load_identity(layout: &PathLayout) -> SecretsResult<VaultIdentity> {
    let path = identity_path(layout);
    let text = Zeroizing::new(
        std::fs::read_to_string(&path).map_err(|source| SecretsError::Io { path, source })?,
    );
    VaultIdentity::from_secret_key(&text)
}

/// Decrypts `vault.age` for the duration of one closure, then wipes it.
pub fn with_vault<R>(
    layout: &PathLayout,
    access: impl FnOnce(&VaultData) -> SecretsResult<R>,
) -> SecretsResult<R> {
    let identity = load_identity(layout)?;
    let data = load_vault(layout, &identity)?;
    access(&data)
}

/// Reads one admin credential for the duration of one closure.
pub fn with_admin_secret<R>(
    layout: &PathLayout,
    key: &str,
    access: impl FnOnce(&Zeroizing<String>) -> SecretsResult<R>,
) -> SecretsResult<R> {
    with_vault(layout, |data| {
        let value = data
            .admin
            .get(key)
            .ok_or_else(|| SecretsError::MissingKey(format!("admin.{key}")))?;
        access(value)
    })
}

/// Reads one stack credential for the duration of one closure.
pub fn with_stack_secret<R>(
    layout: &PathLayout,
    stack: &str,
    key: &str,
    access: impl FnOnce(&Zeroizing<String>) -> SecretsResult<R>,
) -> SecretsResult<R> {
    with_vault(layout, |data| {
        let value = data
            .stack_values(stack)
            .and_then(|values| values.get(key))
            .ok_or_else(|| SecretsError::MissingKey(format!("stacks.{stack}.{key}")))?;
        access(value)
    })
}
