//! Strong password generation and manual secret strength checks.

use std::collections::BTreeSet;

use rand::Rng;
use zeroize::Zeroizing;

/// Default length of generated preset passwords.
pub const GENERATED_PASSWORD_LENGTH: usize = 32;

/// URL, shell, and `.env` safe alphabet (no `$`, quotes, backslashes, or spaces).
pub const SAFE_PASSWORD_ALPHABET: &str =
    "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Minimum manual secret length before a weak-password warning is shown.
pub const MIN_RECOMMENDED_SECRET_LENGTH: usize = 12;

/// Generates a strong random password for a preset secret.
#[must_use]
pub fn generate_preset_password() -> Zeroizing<String> {
    generate_safe_password(GENERATED_PASSWORD_LENGTH)
}

/// Generates a strong random password of `length` safe characters.
#[must_use]
pub fn generate_safe_password(length: usize) -> Zeroizing<String> {
    let alphabet = SAFE_PASSWORD_ALPHABET.as_bytes();
    let mut rng = rand::rng();
    let mut password = Zeroizing::new(String::with_capacity(length));
    for _ in 0..length {
        let index = rng.random_range(0..alphabet.len());
        if let Some(byte) = alphabet.get(index) {
            password.push(char::from(*byte));
        }
    }
    password
}

/// Returns a warning when a manually entered secret looks weak or short.
#[must_use]
pub fn secret_strength_warning(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Some("Warning: the secret value is empty.".to_owned());
    }
    let length = trimmed.chars().count();
    if length < MIN_RECOMMENDED_SECRET_LENGTH {
        return Some(format!(
            "Warning: this secret is short ({length} characters). Use at least \
             {MIN_RECOMMENDED_SECRET_LENGTH} characters."
        ));
    }
    let distinct = trimmed.chars().collect::<BTreeSet<_>>().len();
    if distinct < 4 {
        return Some(
            "Warning: this secret uses very few distinct characters. Choose a stronger password."
                .to_owned(),
        );
    }
    None
}
