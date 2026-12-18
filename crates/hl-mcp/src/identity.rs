//! Master identity loading and RFC 6238 verification for privileged MCP tools.

use hl_core::{Manifest, PathLayout};
use hl_secrets::{TotpSeed, VaultIdentity, load_totp};

use crate::error::{McpError, McpResult};

/// Re-exported from `hl-secrets` so every entry point shares one TOTP account label.
pub use hl_secrets::TOTP_ACCOUNT;

/// TOTP issuer derived from the manifest node name via the canonical policy.
#[must_use]
pub fn totp_issuer(manifest: &Manifest) -> String {
    hl_secrets::canonical_totp_issuer(Some(&manifest.node.name)).to_owned()
}

/// Loads the master age identity, preferring systemd credentials like the daemon.
pub fn load_identity(layout: &PathLayout) -> McpResult<VaultIdentity> {
    Ok(hl_secrets::load_identity(layout)?)
}

/// Loads the encrypted TOTP seed using the master identity.
pub fn load_seed(layout: &PathLayout) -> McpResult<TotpSeed> {
    let identity = load_identity(layout)?;
    Ok(load_totp(layout, &identity)?)
}

/// Verifies a 6-digit code against the stored seed at the current time.
pub fn verify_totp(layout: &PathLayout, manifest: &Manifest, code: &str) -> McpResult<()> {
    verify_totp_at(layout, manifest, code, hl_ipc::now_unix())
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
