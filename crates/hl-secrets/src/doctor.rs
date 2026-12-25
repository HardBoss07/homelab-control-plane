//! Vault decryption probe shared by the `hl-cli doctor` report and the web
//! console doctor endpoint.

use hl_core::PathLayout;

use crate::error::SecretsResult;
use crate::scoped::load_identity;
use crate::vault::load_vault;

/// Runs the shared vault decryption probe: loads the saved identity, decrypts
/// `secrets/vault.age`, and returns the admin key count without exposing
/// plaintext vault values.
pub fn vault_check(layout: &PathLayout) -> SecretsResult<usize> {
    let identity = load_identity(layout)?;
    let data = load_vault(layout, &identity)?;
    Ok(data.admin.len())
}

/// Formats the doctor pass detail shared by both doctor surfaces.
#[must_use]
pub fn vault_pass_detail(admin_keys: usize) -> String {
    format!("decrypted ({admin_keys} admin keys)")
}
