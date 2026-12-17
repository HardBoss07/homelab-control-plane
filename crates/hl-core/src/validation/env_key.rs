//! Shared allowlist for environment variable key names.

/// Returns true for `[A-Za-z_][A-Za-z0-9_]*` environment key names.
#[must_use]
pub fn is_valid_env_key(key: &str) -> bool {
    let mut characters = key.chars();
    let valid_first = characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_');
    valid_first && characters.all(|rest| rest.is_ascii_alphanumeric() || rest == '_')
}
