use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{InspectError, InspectResult};
use crate::model::InspectedSource;

/// Environment template filenames checked in discovery order.
pub const ENV_TEMPLATE_FILENAMES: [&str; 3] = [".env.example", ".env.sample", ".env.template"];

/// Semantic category used by the wizard to guide secret auto-generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EnvVariableClass {
    /// Database host, name, user, password, or connection URL.
    Database,
    /// Secret material such as tokens, keys, and passwords.
    Secret,
    /// Public or externally reachable URL, domain, or origin.
    PublicUrl,
    /// General application configuration.
    General,
}

/// Environment variable discovered in an upstream `.env.example` file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvVariable {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    pub class: EnvVariableClass,
}

impl EnvVariable {
    /// Classifies a key by name alone.
    #[must_use]
    pub fn classify(key: &str) -> EnvVariableClass {
        classify_key(key, None)
    }
}

/// Returns the first environment template present in `dir`, if any.
#[must_use]
pub fn find_env_template(dir: &Path) -> Option<PathBuf> {
    ENV_TEMPLATE_FILENAMES
        .iter()
        .map(|name| dir.join(name))
        .find(|path| path.is_file())
}

/// Parses an environment template file from disk.
pub fn parse_env_template_file(path: &Path) -> InspectResult<Vec<EnvVariable>> {
    let contents = fs::read_to_string(path).map_err(|source| InspectError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    Ok(parse_env_template_str(&contents))
}

/// Parses `.env` syntax into classified variable descriptors.
///
/// Comment lines directly above a key document that key. Inline comments are
/// detached when separated from the value by whitespace.
#[must_use]
pub fn parse_env_template_str(input: &str) -> Vec<EnvVariable> {
    let mut variables: Vec<EnvVariable> = Vec::new();
    let mut pending_comment: Vec<String> = Vec::new();

    for raw_line in input.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            pending_comment.clear();
            continue;
        }
        if let Some(comment) = line.strip_prefix('#') {
            let text = comment.trim();
            if !text.is_empty() {
                pending_comment.push(text.to_owned());
            }
            continue;
        }

        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key
            .trim()
            .strip_prefix("export ")
            .unwrap_or(key.trim())
            .trim();
        if !is_valid_key(key) || variables.iter().any(|existing| existing.key == key) {
            pending_comment.clear();
            continue;
        }

        let (value, inline_comment) = split_inline_comment(value.trim());
        let default_value = unquote(value).filter(|text| !text.is_empty());
        let comment = if pending_comment.is_empty() {
            inline_comment
        } else {
            Some(pending_comment.join(" "))
        };
        pending_comment.clear();

        let class = classify_key(key, default_value.as_deref());
        variables.push(EnvVariable {
            key: key.to_owned(),
            default_value,
            comment,
            class,
        });
    }

    variables
}

/// Appends all discovered keys to an inspection result, preserving order.
pub fn apply_env_template(source: &mut InspectedSource, variables: &[EnvVariable]) {
    for variable in variables {
        source.add_env_key(variable.key.clone());
    }
}

/// Classifies a key using its name and optional default value.
#[must_use]
pub fn classify_key(key: &str, default_value: Option<&str>) -> EnvVariableClass {
    let upper = key.to_ascii_uppercase();
    if looks_like_database(&upper) {
        EnvVariableClass::Database
    } else if looks_like_secret(&upper) {
        EnvVariableClass::Secret
    } else if looks_like_public_url(&upper, default_value) {
        EnvVariableClass::PublicUrl
    } else {
        EnvVariableClass::General
    }
}

fn looks_like_database(upper: &str) -> bool {
    const ENGINE_MARKERS: [&str; 7] = [
        "DATABASE",
        "POSTGRES",
        "POSTGRESQL",
        "MYSQL",
        "MARIADB",
        "REDIS",
        "MONGO",
    ];
    ENGINE_MARKERS.iter().any(|marker| upper.contains(marker))
        || upper.starts_with("DB_")
        || upper.ends_with("_DB")
        || upper == "DB"
}

fn looks_like_secret(upper: &str) -> bool {
    const SECRET_MARKERS: [&str; 8] = [
        "SECRET",
        "TOKEN",
        "PASSWORD",
        "PASSWD",
        "API_KEY",
        "APIKEY",
        "PRIVATE_KEY",
        "ENCRYPTION_KEY",
    ];
    SECRET_MARKERS.iter().any(|marker| upper.contains(marker))
        || upper.ends_with("_KEY")
        || upper.ends_with("_CREDENTIALS")
}

fn looks_like_public_url(upper: &str, default_value: Option<&str>) -> bool {
    const URL_MARKERS: [&str; 5] = ["URL", "URI", "ORIGIN", "DOMAIN", "HOSTNAME"];
    if URL_MARKERS.iter().any(|marker| upper.contains(marker)) {
        return true;
    }
    default_value.is_some_and(|value| {
        let lower = value.trim().to_ascii_lowercase();
        lower.starts_with("http://") || lower.starts_with("https://")
    })
}

fn is_valid_key(key: &str) -> bool {
    let mut characters = key.chars();
    let valid_first = characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_');
    valid_first && characters.all(|rest| rest.is_ascii_alphanumeric() || rest == '_')
}

fn split_inline_comment(value: &str) -> (&str, Option<String>) {
    let mut quote: Option<char> = None;
    let mut previous_whitespace = false;
    for (index, character) in value.char_indices() {
        match character {
            '"' | '\'' if quote == Some(character) => quote = None,
            '"' | '\'' if quote.is_none() => quote = Some(character),
            '#' if quote.is_none() && previous_whitespace => {
                let text = value[index + 1..].trim();
                let comment = (!text.is_empty()).then(|| text.to_owned());
                return (value[..index].trim_end(), comment);
            }
            _ => {}
        }
        previous_whitespace = character.is_whitespace();
    }
    (value, None)
}

fn unquote(value: &str) -> Option<String> {
    if value.is_empty() {
        return None;
    }
    for quote in ['"', '\''] {
        if value.len() >= 2 && value.starts_with(quote) && value.ends_with(quote) {
            return Some(value[1..value.len() - 1].to_owned());
        }
    }
    Some(value.to_owned())
}
