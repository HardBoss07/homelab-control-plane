use hl_core::{Manifest, PathLayout, sha256_hex};

use crate::cloudflare::TunnelConfiguration;
use crate::error::{IngressError, IngressResult};
use crate::traefik::{render_dynamic_yaml, write_dynamic};

/// Result of comparing desired Traefik state with the file on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriftStatus {
    /// Local `dynamic.yml` matches the desired digest.
    InSync { digest: String },
    /// `dynamic.yml` does not exist yet.
    Missing { desired: String },
    /// Local file content differs from the desired configuration.
    Drifted { desired: String, actual: String },
}

impl DriftStatus {
    /// Returns true when the local file must be rewritten.
    #[must_use]
    pub const fn needs_repair(&self) -> bool {
        !matches!(self, Self::InSync { .. })
    }
}

/// Computes the desired Traefik digest from the manifest.
pub fn desired_digest(manifest: &Manifest) -> IngressResult<String> {
    let rendered = render_dynamic_yaml(manifest)?;
    Ok(sha256_hex(rendered.as_bytes()))
}

/// Reads and hashes the local Traefik configuration, if present.
pub fn local_digest(layout: &PathLayout) -> IngressResult<Option<String>> {
    let path = layout.traefik_dynamic_path();
    match std::fs::read(&path) {
        Ok(bytes) => Ok(Some(sha256_hex(&bytes))),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(IngressError::Io { path, source }),
    }
}

/// Compares the desired Traefik state with `runtime/traefik/dynamic.yml`.
pub fn check_local_drift(layout: &PathLayout, manifest: &Manifest) -> IngressResult<DriftStatus> {
    let desired = desired_digest(manifest)?;
    match local_digest(layout)? {
        None => Ok(DriftStatus::Missing { desired }),
        Some(actual) if actual == desired => Ok(DriftStatus::InSync { digest: desired }),
        Some(actual) => Ok(DriftStatus::Drifted { desired, actual }),
    }
}

/// Rewrites `dynamic.yml` when it drifted. Returns true when a repair occurred.
pub fn reconcile_local(layout: &PathLayout, manifest: &Manifest) -> IngressResult<bool> {
    let status = check_local_drift(layout, manifest)?;
    if status.needs_repair() {
        write_dynamic(layout, manifest)?;
        return Ok(true);
    }
    Ok(false)
}

/// Hashes a Cloudflare tunnel configuration for remote drift comparison.
pub fn tunnel_digest(config: &TunnelConfiguration) -> IngressResult<String> {
    let encoded = serde_json::to_vec(config)?;
    Ok(sha256_hex(&encoded))
}

/// Compares desired and live tunnel configurations.
pub fn check_tunnel_drift(
    desired: &TunnelConfiguration,
    live: &TunnelConfiguration,
) -> IngressResult<DriftStatus> {
    let desired_digest = tunnel_digest(desired)?;
    let actual = tunnel_digest(live)?;
    if desired_digest == actual {
        Ok(DriftStatus::InSync {
            digest: desired_digest,
        })
    } else {
        Ok(DriftStatus::Drifted {
            desired: desired_digest,
            actual,
        })
    }
}
