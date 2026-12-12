//! Master `age` identity loading for systemd credentials and manual installs.

use std::path::PathBuf;

use hl_core::PathLayout;
use hl_secrets::VaultIdentity;
use zeroize::Zeroizing;

use crate::error::{DaemonError, DaemonResult};

/// Credential name delivered by systemd `LoadCredentialEncrypted`.
pub const CREDENTIAL_NAME: &str = "age-identity";

/// Returns `$CREDENTIALS_DIRECTORY/age-identity` when systemd provides it.
#[must_use]
pub fn credential_path_from_env() -> Option<PathBuf> {
    std::env::var_os("CREDENTIALS_DIRECTORY")
        .map(PathBuf::from)
        .map(|directory| directory.join(CREDENTIAL_NAME))
}

/// Resolves the identity file, preferring systemd credentials over `secrets/`.
#[must_use]
pub fn resolve_identity_path(layout: &PathLayout) -> PathBuf {
    match credential_path_from_env() {
        Some(path) if path.is_file() => path,
        _ => layout.secrets_dir().join("identity.key"),
    }
}

/// Loads and parses the master identity, holding the secret in `Zeroizing` memory.
pub fn load_identity(layout: &PathLayout) -> DaemonResult<VaultIdentity> {
    let path = resolve_identity_path(layout);
    let text =
        Zeroizing::new(
            std::fs::read_to_string(&path).map_err(|source| DaemonError::Io {
                path: path.clone(),
                source,
            })?,
        );
    VaultIdentity::from_secret_key(&text).map_err(DaemonError::from)
}
