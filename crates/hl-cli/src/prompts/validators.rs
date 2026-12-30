//! Pure input validators shared by terminal prompts and callers.

use hl_core::validation::{
    is_valid_env_key, validate_cgnat_ip, validate_git_https_url, validate_hostname, validate_port,
    validate_stack_name,
};

fn clean(error: impl ToString) -> String {
    let text = error.to_string();
    let text = text
        .strip_prefix("manifest validation failed: ")
        .unwrap_or(&text)
        .trim_end_matches('.')
        .to_owned();
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_ascii_lowercase(), chars.as_str()),
        None => text,
    }
}

/// Rejects empty or non-ASCII node names.
pub fn node_name(value: &str) -> Result<(), String> {
    let trimmed = value.trim();
    if !trimmed.is_empty()
        && trimmed
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
    {
        Ok(())
    } else {
        Err("node name must use ASCII letters, digits, '-' or '_'".into())
    }
}

/// Requires a dotted domain name without whitespace.
pub fn root_domain(value: &str) -> Result<(), String> {
    let trimmed = value.trim().trim_end_matches('.');
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) || !trimmed.contains('.') {
        return Err("root domain must be a dotted domain name".into());
    }
    validate_hostname(trimmed).map_err(clean)
}

/// Requires an IPv4 address inside the Tailscale CGNAT range.
pub fn tailscale_ip(value: &str) -> Result<(), String> {
    validate_cgnat_ip(value.trim()).map_err(clean)
}

/// Requires a lowercase stack directory name.
pub fn stack_name(value: &str) -> Result<(), String> {
    validate_stack_name(value.trim()).map_err(clean)
}

/// Requires an `https://` Git clone URL without embedded credentials.
pub fn git_https_url(value: &str) -> Result<(), String> {
    validate_git_https_url(value.trim()).map_err(clean)
}

/// Requires a non-empty value after trimming.
pub fn nonempty(value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        Err("value cannot be empty".into())
    } else {
        Ok(())
    }
}

/// Requires a non-empty subdomain hostname without whitespace.
///
/// Multi-label values containing dots are allowed and used as full hostnames.
pub fn subdomain(value: &str) -> Result<(), String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) {
        return Err("subdomain cannot be empty or contain whitespace".into());
    }
    validate_hostname(trimmed).map_err(clean)
}

/// Requires a decimal port in the range 1-65535.
pub fn port(value: &str) -> Result<(), String> {
    let parsed = value
        .trim()
        .parse::<u16>()
        .map_err(|_| "enter a port number between 1 and 65535".to_owned())?;
    validate_port(parsed).map_err(clean)
}

/// Accepts a blank value or a non-negative integer.
pub fn optional_u32(value: &str) -> Result<(), String> {
    let trimmed = value.trim();
    if trimmed.is_empty() || trimmed.parse::<u32>().is_ok() {
        Ok(())
    } else {
        Err("enter a non-negative integer or leave blank".into())
    }
}

/// Requires exactly six ASCII digits for a TOTP code.
pub fn totp_code(value: &str) -> Result<(), String> {
    let trimmed = value.trim();
    if trimmed.len() == 6 && trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        Ok(())
    } else {
        Err("enter the 6-digit code from your authenticator app".into())
    }
}

/// Requires a valid environment variable key.
pub fn secret_key(value: &str) -> Result<(), String> {
    let trimmed = value.trim();
    if is_valid_env_key(trimmed) {
        Ok(())
    } else {
        Err("secret key must match [A-Za-z_][A-Za-z0-9_]*".into())
    }
}

/// Accepts a blank custom secret key or one valid environment key.
pub fn optional_secret_key(value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        Ok(())
    } else {
        secret_key(value)
    }
}
