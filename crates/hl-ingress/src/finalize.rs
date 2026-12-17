//! Shared core-ingress finalize sequence for the init, apply, and bootstrap flows.

use hl_core::{Manifest, PathLayout};
use hl_secrets::VaultData;

use crate::error::IngressResult;
use crate::static_config::write_core_ingress;
use crate::traefik::write_dynamic;

/// Resolves the Cloudflare tunnel id named by the manifest ingress config.
///
/// Tries the declared key spelling first, then uppercase and lowercase
/// variants. The lowercase fallback is intentional legacy support for
/// vaults written before the tunnel key became configurable in the
/// manifest, so it lives in one place instead of at every call site.
#[must_use]
pub fn tunnel_id(manifest: &Manifest, vault: &VaultData) -> Option<String> {
    let key = &manifest.ingress.cf_tunnel_id_key;
    vault
        .admin_value(key)
        .or_else(|| vault.admin_value(&key.to_ascii_uppercase()))
        .or_else(|| vault.admin_value(&key.to_ascii_lowercase()))
        .map(str::to_owned)
}

/// Writes the static Traefik config, the dynamic config, and the Cloudflare
/// DNS token file after a manifest or vault change.
pub fn finalize_core_ingress(
    layout: &PathLayout,
    manifest: &Manifest,
    vault: &VaultData,
) -> IngressResult<()> {
    let tunnel = tunnel_id(manifest, vault);
    write_core_ingress(layout, manifest, tunnel.as_deref())?;
    write_dynamic(layout, manifest)?;
    hl_secrets::materialize_cf_dns_token(layout, vault)?;
    Ok(())
}
