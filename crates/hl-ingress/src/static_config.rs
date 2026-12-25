//! Static Traefik entrypoints and cloudflared tunnel configuration.

use std::path::{Path, PathBuf};

use hl_core::{Manifest, PathLayout, atomic_write_str};

use crate::cloudflare::plan_ingress;
use crate::error::{IngressError, IngressResult};
use crate::traefik::{
    CERT_RESOLVER, DNS_RESOLVER, HTTPS_PORT, TAILSCALE_ENTRYPOINT, TAILSCALE_INTERNAL_PORT,
    WEBSECURE_ENTRYPOINT,
};

/// Renders the Traefik static configuration that defines both entrypoints.
#[must_use]
pub fn render_static_yaml(manifest: &Manifest) -> String {
    let domain = manifest.node.domain.trim();
    format!(
        "entryPoints:\n  {WEBSECURE_ENTRYPOINT}:\n    address: \":{HTTPS_PORT}\"\n  {TAILSCALE_ENTRYPOINT}:\n    address: \":{TAILSCALE_INTERNAL_PORT}\"\nproviders:\n  file:\n    directory: /etc/traefik\n    watch: true\ncertificatesResolvers:\n  {CERT_RESOLVER}:\n    acme:\n      email: \"admin@{domain}\"\n      storage: /letsencrypt/acme.json\n      dnsChallenge:\n        provider: cloudflare\n        resolvers:\n          - \"{DNS_RESOLVER}\"\n"
    )
}

/// Renders the cloudflared configuration for the current tunnel ID.
#[must_use]
pub fn render_cloudflared_yaml(manifest: &Manifest, tunnel_id: &str) -> String {
    let desired = plan_ingress(manifest, tunnel_id);
    let mut text = format!(
        "tunnel: {tunnel_id}\ncredentials-file: /etc/cloudflared/credentials.json\ningress:\n"
    );
    for rule in &desired.tunnel.config.ingress {
        if let Some(hostname) = &rule.hostname {
            text.push_str(&format!(
                "  - hostname: {hostname}\n    service: {}\n",
                rule.service
            ));
            if let Some(origin) = &rule.origin_request
                && origin.no_tls_verify == Some(true)
            {
                text.push_str("    originRequest:\n      noTLSVerify: true\n");
            }
        } else {
            text.push_str(&format!("  - service: {}\n", rule.service));
        }
    }
    text
}

/// Writes the static Traefik configuration when it drifted.
pub fn write_static_config(layout: &PathLayout, manifest: &Manifest) -> IngressResult<()> {
    let traefik = layout.traefik_dir();
    ensure_dir(&traefik)?;
    write_if_changed(&layout.traefik_static_path(), &render_static_yaml(manifest))
}

/// Writes the cloudflared config for `tunnel_id` when it drifted.
///
/// Returns true when the file content changed, so callers can decide whether
/// the cloudflared container needs a restart.
pub fn write_cloudflared_config(
    layout: &PathLayout,
    manifest: &Manifest,
    tunnel_id: &str,
) -> IngressResult<bool> {
    let target = layout.cloudflared_config_path();
    let contents = render_cloudflared_yaml(manifest, tunnel_id);
    let unchanged = std::fs::read_to_string(&target).is_ok_and(|existing| existing == contents);
    if unchanged {
        return Ok(false);
    }
    let cloudflared = layout.cloudflared_dir();
    ensure_dir(&cloudflared)?;
    write_if_changed(&target, &contents)?;
    Ok(true)
}

/// Writes the static Traefik file and, when a tunnel is known, the cloudflared file.
pub fn write_core_ingress(
    layout: &PathLayout,
    manifest: &Manifest,
    tunnel_id: Option<&str>,
) -> IngressResult<()> {
    write_static_config(layout, manifest)?;
    if let Some(tunnel_id) = tunnel_id {
        let _ = write_cloudflared_config(layout, manifest, tunnel_id)?;
    }
    Ok(())
}

/// Rewrites `target` atomically only when its content differs from `contents`.
fn write_if_changed(target: &Path, contents: &str) -> IngressResult<()> {
    if std::fs::read_to_string(target).is_ok_and(|existing| existing == contents) {
        return Ok(());
    }
    atomic_write_str(target, contents)?;
    Ok(())
}

fn ensure_dir(directory: &Path) -> IngressResult<()> {
    std::fs::create_dir_all(directory).map_err(|source| IngressError::Io {
        path: PathBuf::from(directory),
        source,
    })
}
