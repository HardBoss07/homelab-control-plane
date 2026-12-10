//! Master identity loading and RFC 6238 verification for privileged MCP tools.

use hl_core::{Manifest, PathLayout};
use hl_secrets::{TotpSeed, VaultIdentity, load_totp};

use crate::error::{McpError, McpResult};

/// Authenticator account name used for TOTP enrollment.
pub const TOTP_ACCOUNT: &str = "admin";

/// TOTP issuer derived from the manifest node name.
#[must_use]
pub fn totp_issuer(manifest: &Manifest) -> String {
    manifest.node.name.clone()
}

/// Loads the saved age identity from `secrets/identity.key`.
pub fn load_identity(layout: &PathLayout) -> McpResult<VaultIdentity> {
    let path = layout.secrets_dir().join("identity.key");
    let text = std::fs::read_to_string(&path).map_err(|source| McpError::Io { path, source })?;
    Ok(VaultIdentity::from_secret_key(&text)?)
}

/// Loads the encrypted TOTP seed using the master identity.
pub fn load_seed(layout: &PathLayout) -> McpResult<TotpSeed> {
    let identity = load_identity(layout)?;
    Ok(load_totp(layout, &identity)?)
}

/// Verifies a 6-digit code against the stored seed at the current time.
pub fn verify_totp(layout: &PathLayout, manifest: &Manifest, code: &str) -> McpResult<()> {
    verify_totp_at(layout, manifest, code, homelab_d::clock::now_unix())
}

/// Verifies a 6-digit code at an explicit Unix timestamp.
pub fn verify_totp_at(
    layout: &PathLayout,
    manifest: &Manifest,
    code: &str,
    now: u64,
) -> McpResult<()> {
    if code.trim().is_empty() {
        return Err(McpError::TotpRequired);
    }
    let seed = load_seed(layout)?;
    seed.verify_code(&totp_issuer(manifest), TOTP_ACCOUNT, code.trim(), now)?;
    Ok(())
}
