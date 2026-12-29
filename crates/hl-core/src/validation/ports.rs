//! Cross-stack port claim validation.
//!
//! The control plane publishes no host ports by design: public and zero-trust
//! traffic arrives through outbound Cloudflare tunnels and private services bind
//! only to the Tailscale mesh. This module still guards the one invariant that
//! matters when a future stack does publish a host port: two stacks may never
//! claim the same host-published port. Internal container ports behind Traefik
//! on the shared `proxy-net` may be reused freely across stacks and are never
//! compared here.

use std::collections::BTreeMap;

use super::host::validate_port;
use crate::error::{CoreError, CoreResult};

/// Whether a port claim collides with another stack or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortScope {
    /// The port is published on the host. It must be unique across stacks.
    Host,
    /// The port is reachable only inside a Docker network. It may be shared.
    Internal,
}

/// One port claimed by a service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortClaim {
    /// Name of the owner that claims the port, used in error messages.
    pub owner: String,
    /// Scope of the claim: host published or internal container port.
    pub scope: PortScope,
    /// The port number being claimed.
    pub port: u16,
}

/// Rejects duplicate host-published ports while allowing internal port reuse.
///
/// Every claim must be a valid port in the range `1..=65535`. Claims scoped
/// [`PortScope::Internal`] are never compared and always pass. Only claims
/// scoped [`PortScope::Host`] participate in collision detection, so two
/// stacks that share an internal container port such as `80` succeed while two
/// stacks that both publish host port `8080` fail.
pub fn validate_port_claims(claims: &[PortClaim]) -> CoreResult<()> {
    let mut owners: BTreeMap<u16, &str> = BTreeMap::new();
    for claim in claims {
        validate_port(claim.port)?;
        if claim.scope == PortScope::Host {
            if let Some(first_owner) = owners.get(&claim.port) {
                return Err(invalid(format!(
                    "host port {} is claimed by both '{}' and '{}'",
                    claim.port, first_owner, claim.owner
                )));
            }
            owners.insert(claim.port, claim.owner.as_str());
        }
    }
    Ok(())
}

fn invalid(message: impl Into<String>) -> CoreError {
    CoreError::Validation(message.into())
}
