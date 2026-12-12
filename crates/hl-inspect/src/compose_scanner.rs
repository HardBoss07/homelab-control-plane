//! Scans Compose YAML for `${VAR}` secret references and generates replacements.

use rand::RngCore;

/// Default number of random bytes in a generated secret.
pub const DEFAULT_SECRET_BYTES: usize = 32;

/// One `${VAR}` reference found in a Compose file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretReference {
    pub key: String,
    pub default: Option<String>,
}

/// Returns every distinct `${VAR}` reference in document order.
///
/// Supports `${VAR}`, `${VAR:-default}`, `${VAR-default}`, and `${VAR:?message}`.
#[must_use]
pub fn scan_compose_secrets(compose: &str) -> Vec<SecretReference> {
    let mut references: Vec<SecretReference> = Vec::new();
    let mut rest = compose;
    while let Some(start) = rest.find("${") {
        rest = &rest[start + 2..];
        let Some(end) = rest.find('}') else {
            break;
        };
        let body = &rest[..end];
        rest = &rest[end + 1..];
        let parsed = parse_reference(body);
        if let Some(reference) = parsed
            && !references
                .iter()
                .any(|existing| existing.key == reference.key)
        {
            references.push(reference);
        }
    }
    references
}

fn parse_reference(body: &str) -> Option<SecretReference> {
    let (key, remainder) = match body.find([':', '-']) {
        Some(index) => (&body[..index], Some(&body[index..])),
        None => (body, None),
    };
    if !is_env_key(key) {
        return None;
    }
    let default = remainder.and_then(|remainder| {
        let value = remainder
            .strip_prefix(":-")
            .or_else(|| remainder.strip_prefix('-'))?;
        (!value.is_empty()).then(|| value.to_owned())
    });
    Some(SecretReference {
        key: key.to_owned(),
        default,
    })
}

fn is_env_key(key: &str) -> bool {
    let mut characters = key.chars();
    let valid_first = characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_');
    valid_first && characters.all(|rest| rest.is_ascii_alphanumeric() || rest == '_')
}

/// Generates a cryptographically random lowercase-hex secret.
#[must_use]
pub fn generate_secret(byte_len: usize) -> String {
    let mut bytes = vec![0u8; byte_len];
    rand::rng().fill_bytes(&mut bytes);
    let mut secret = String::with_capacity(byte_len * 2);
    for byte in bytes {
        secret.push_str(&format!("{byte:02x}"));
    }
    secret
}
