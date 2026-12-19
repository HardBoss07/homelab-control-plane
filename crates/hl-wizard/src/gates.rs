use std::collections::BTreeMap;

use hl_core::{
    DEFAULT_CF_ACCOUNT_ID_KEY, DEFAULT_CF_API_TOKEN_KEY, DEFAULT_CF_TUNNEL_ID_KEY,
    DEFAULT_CF_ZONE_ID_KEY, Exposure,
};
use hl_secrets::VaultData;
use rand::RngCore;

use crate::data::SecretValues;

/// Admin vault keys required before public or Zero Trust routes can be compiled.
pub const REQUIRED_CLOUDFLARE_KEYS: [&str; 4] = [
    DEFAULT_CF_API_TOKEN_KEY,
    DEFAULT_CF_ACCOUNT_ID_KEY,
    DEFAULT_CF_ZONE_ID_KEY,
    DEFAULT_CF_TUNNEL_ID_KEY,
];

/// Returns true when the exposure tier requires Cloudflare tunnel credentials.
#[must_use]
pub const fn exposure_requires_cloudflare(exposure: Exposure) -> bool {
    matches!(exposure, Exposure::Public | Exposure::ZeroTrust)
}

/// Checks a zeroizing secret buffer for the complete Cloudflare credential set.
#[must_use]
pub fn secrets_contain_cloudflare(values: &SecretValues) -> bool {
    REQUIRED_CLOUDFLARE_KEYS.iter().all(|key| {
        values
            .get(*key)
            .is_some_and(|value| !value.trim().is_empty())
    })
}

/// Checks a plain input map for the complete Cloudflare credential set.
#[must_use]
pub fn map_contains_cloudflare(values: &BTreeMap<String, String>) -> bool {
    REQUIRED_CLOUDFLARE_KEYS.iter().all(|key| {
        values
            .get(*key)
            .is_some_and(|value| !value.trim().is_empty())
    })
}

/// Checks the decrypted admin vault for the complete Cloudflare credential set.
#[must_use]
pub fn vault_has_cloudflare(vault: &VaultData) -> bool {
    REQUIRED_CLOUDFLARE_KEYS.iter().all(|key| {
        vault
            .admin_value_case_tolerant(key)
            .is_some_and(|value| !value.trim().is_empty())
    })
}

/// Returns missing Cloudflare key names for a clear prerequisite message.
#[must_use]
pub fn missing_cloudflare_keys(values: &SecretValues) -> Vec<&'static str> {
    REQUIRED_CLOUDFLARE_KEYS
        .iter()
        .copied()
        .filter(|key| values.get(*key).is_none_or(|value| value.trim().is_empty()))
        .collect()
}

/// Generates a random hex secret suitable for auto-generated stack credentials.
#[must_use]
pub fn generate_secret(byte_length: usize) -> String {
    let mut buffer = vec![0_u8; byte_length];
    rand::rng().fill_bytes(&mut buffer);
    hex::encode(buffer)
}
