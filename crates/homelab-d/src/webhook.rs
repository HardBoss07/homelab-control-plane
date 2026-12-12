//! GitHub webhook signature verification and payload matching.

pub mod payload;
pub mod provider;
pub mod replay;
pub mod router;

use hmac::{Hmac, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;

pub use payload::matching_stacks;
pub use provider::Provider;
pub use replay::{DELIVERY_HEADER, DeliveryCache};
pub use router::router;

/// Canonical GitHub HMAC signature header.
pub const SIGNATURE_HEADER: &str = "x-hub-signature-256";

/// Verifies an `X-Hub-Signature-256` header against the raw request body.
///
/// Empty secrets always fail so an unconfigured daemon cannot accept webhooks.
#[must_use]
pub fn verify_signature(secret: &[u8], body: &[u8], header: &str) -> bool {
    verify_hmac(secret, body, header, true)
}

/// Verifies an HMAC-SHA256 header, optionally requiring a `sha256=` prefix.
#[must_use]
pub fn verify_hmac(secret: &[u8], body: &[u8], header: &str, prefixed: bool) -> bool {
    if secret.is_empty() {
        return false;
    }
    let trimmed = header.trim();
    let encoded = if prefixed {
        let Some(encoded) = trimmed.strip_prefix("sha256=") else {
            return false;
        };
        encoded
    } else {
        trimmed
    };
    let Ok(expected) = hex::decode(encoded) else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret) else {
        return false;
    };
    mac.update(body);
    let computed = mac.finalize().into_bytes();
    computed.len() == expected.len() && bool::from(computed.as_slice().ct_eq(expected.as_slice()))
}
