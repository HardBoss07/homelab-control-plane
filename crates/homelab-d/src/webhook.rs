//! GitHub webhook signature verification and payload matching.

pub mod payload;
pub mod replay;
pub mod router;

use hmac::{Hmac, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;

pub use payload::matching_stacks;
pub use replay::{DELIVERY_HEADER, DeliveryCache};
pub use router::router;

/// Canonical GitHub HMAC signature header.
pub const SIGNATURE_HEADER: &str = "x-hub-signature-256";

/// Verifies an `X-Hub-Signature-256` header against the raw request body.
///
/// Empty secrets always fail so an unconfigured daemon cannot accept webhooks.
#[must_use]
pub fn verify_signature(secret: &[u8], body: &[u8], header: &str) -> bool {
    if secret.is_empty() {
        return false;
    }
    let Some(encoded) = header.trim().strip_prefix("sha256=") else {
        return false;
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
