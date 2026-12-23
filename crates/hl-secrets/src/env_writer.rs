use std::collections::BTreeSet;
use std::path::PathBuf;

use hl_core::{DEFAULT_CF_API_TOKEN_KEY, PathLayout, RUNTIME_ENV_DIR_MODE, atomic_write_secret};
use zeroize::Zeroizing;

use crate::error::{SecretsError, SecretsResult};
use crate::vault::secrets_io;
use crate::vault_model::VaultData;

/// Renders and atomically writes `/run/homelab-d/env/<stack>.env` with mode `0600`.
///
/// Only keys listed in `keys` are materialized. Admin credentials and other stacks are never
/// included.
pub fn materialize_stack_env(
    layout: &PathLayout,
    stack: &str,
    data: &VaultData,
    keys: &[String],
) -> SecretsResult<PathBuf> {
    let empty = std::collections::BTreeMap::new();
    let values = match data.stack_values(stack) {
        Some(values) => values,
        None if keys.is_empty() => &empty,
        None => return Err(SecretsError::MissingKey(format!("stacks.{stack}"))),
    };

    let mut entries = Vec::with_capacity(keys.len());
    let mut seen = BTreeSet::new();
    for key in keys {
        if !seen.insert(key.as_str()) {
            continue;
        }
        let value = values
            .get(key)
            .ok_or_else(|| SecretsError::MissingKey(format!("stacks.{stack}.{key}")))?;
        entries.push((key.as_str(), value.as_str()));
    }

    let rendered = Zeroizing::new(render_pairs(&entries)?);
    let target = layout.stack_env_file(stack);
    ensure_env_dir(layout)?;
    atomic_write_secret(&target, rendered.as_bytes()).map_err(secrets_io)?;
    Ok(target)
}

/// Writes the Cloudflare DNS API token expected by the Traefik container.
///
/// Returns `Ok(false)` when the vault has no non-empty token.
pub fn materialize_cf_dns_token(layout: &PathLayout, data: &VaultData) -> SecretsResult<bool> {
    materialize_cf_dns_token_for_key(layout, data, DEFAULT_CF_API_TOKEN_KEY)
}

/// Writes the Cloudflare DNS API token resolved from the manifest key name.
///
/// The declared spelling is tried first, then uppercase and lowercase variants,
/// which preserves the legacy `cf_api_token` fallback for the default key.
pub fn materialize_cf_dns_token_for_key(
    layout: &PathLayout,
    data: &VaultData,
    key: &str,
) -> SecretsResult<bool> {
    let Some(token) = data
        .admin_value_case_tolerant(key)
        .filter(|value| !value.is_empty())
    else {
        return Ok(false);
    };
    atomic_write_secret(&layout.cf_dns_token_path(), token.as_bytes()).map_err(secrets_io)?;
    Ok(true)
}

/// Removes a materialized runtime `.env` file after deployment or stack removal.
pub fn remove_stack_env(layout: &PathLayout, stack: &str) -> SecretsResult<()> {
    let target = layout.stack_env_file(stack);
    match std::fs::remove_file(&target) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(SecretsError::Io {
            path: target,
            source,
        }),
    }
}

fn ensure_env_dir(layout: &PathLayout) -> SecretsResult<()> {
    let dir = layout.runtime_env_dir();
    std::fs::create_dir_all(&dir).map_err(|source| SecretsError::Io {
        path: dir.clone(),
        source,
    })?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(RUNTIME_ENV_DIR_MODE))
        .map_err(|source| SecretsError::Io { path: dir, source })?;
    Ok(())
}

/// Renders validated environment key-value pairs into Docker Compose `.env` syntax.
///
/// Values may be plain strings or zeroizing wrappers; each entry is borrowed
/// for the duration of rendering.
pub fn render_env_file<S: AsRef<str>>(entries: &[(String, S)]) -> SecretsResult<String> {
    let pairs: Vec<(&str, &str)> = entries
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_ref()))
        .collect();
    render_pairs(&pairs)
}

fn render_pairs(entries: &[(&str, &str)]) -> SecretsResult<String> {
    let mut rendered = String::new();
    for (key, value) in entries {
        validate_env_key(key)?;
        rendered.push_str(key);
        rendered.push('=');
        rendered.push_str(&escape_env_value(value));
        rendered.push('\n');
    }
    Ok(rendered)
}

/// Escapes a value so Docker Compose reads it literally, including multiline content.
#[must_use]
pub fn escape_env_value(value: &str) -> String {
    if value.is_empty() {
        return "\"\"".to_owned();
    }
    if !needs_quoting(value) {
        return value.to_owned();
    }
    if !value.contains('\'') {
        return format!("'{value}'");
    }
    let mut escaped = String::from("\"");
    for character in value.chars() {
        match character {
            '\n' => escaped.push_str("\\n"),
            '\r' => escaped.push_str("\\r"),
            '\t' => escaped.push_str("\\t"),
            '\\' => escaped.push_str("\\\\"),
            '"' => escaped.push_str("\\\""),
            '$' => escaped.push_str("\\$"),
            other => escaped.push(other),
        }
    }
    escaped.push('"');
    escaped
}

/// Inverse of `escape_env_value` for double-quoted content.
///
/// Decodes the escape pairs written by `escape_env_value` (`\n`, `\r`, `\t`,
/// `\\`, `\"`, and `\$`). Unrecognized escapes are preserved verbatim so
/// unknown content survives the round trip.
#[must_use]
pub fn unescape_env_value(value: &str) -> String {
    let mut result = String::new();
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            result.push(character);
            continue;
        }
        match characters.next() {
            Some('n') => result.push('\n'),
            Some('r') => result.push('\r'),
            Some('t') => result.push('\t'),
            Some('"') => result.push('"'),
            Some('\\') => result.push('\\'),
            Some('$') => result.push('$'),
            Some(other) => {
                result.push('\\');
                result.push(other);
            }
            None => result.push('\\'),
        }
    }
    result
}

fn validate_env_key(key: &str) -> SecretsResult<()> {
    if hl_core::validation::is_valid_env_key(key) {
        Ok(())
    } else {
        Err(SecretsError::InvalidEnvKey(key.to_owned()))
    }
}

fn needs_quoting(value: &str) -> bool {
    value.chars().any(|character| {
        character.is_whitespace()
            || character.is_control()
            || matches!(character, '#' | '\'' | '"' | '\\' | '$' | '=')
    })
}
