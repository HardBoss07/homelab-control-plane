//! Strict redaction of secret material from every MCP response and error string.

use std::path::Path;

use hl_core::{MIN_REDACTABLE_SECRET_LEN, PathLayout};
use hl_secrets::{VaultIdentity, load_vault};
use regex::Regex;
use serde_json::Value;

/// Replacement marker used for every detected secret.
pub const REDACTED: &str = "[REDACTED]";

const ARMORED_AGE: &str =
    r"(?s)-----BEGIN AGE ENCRYPTED FILE-----.*?-----END AGE ENCRYPTED FILE-----";
const AGE_SECRET_KEY: &str = r"AGE-SECRET-KEY-[0-9A-Z]+";

/// Collects known secret values and replaces them in arbitrary text.
#[derive(Debug, Clone, Default)]
pub struct Redactor {
    secrets: Vec<String>,
    armored: Option<Regex>,
    secret_key: Option<Regex>,
}

impl Redactor {
    /// Creates an empty redactor with only pattern based filtering.
    #[must_use]
    pub fn new() -> Self {
        Self {
            secrets: Vec::new(),
            armored: Regex::new(ARMORED_AGE).ok(),
            secret_key: Regex::new(AGE_SECRET_KEY).ok(),
        }
    }

    /// Loads secret values from `.env` files, the identity key, and the vault.
    #[must_use]
    pub fn load(layout: &PathLayout) -> Self {
        let mut redactor = Self::new();
        redactor.load_env_files(layout);
        redactor.load_identity_and_vault(layout);
        redactor.load_secret_files(layout);
        redactor
    }

    /// Registers one secret value for replacement.
    pub fn add_secret(&mut self, value: impl Into<String>) {
        let value = value.into();
        let value = value.trim().to_owned();
        if value.len() < MIN_REDACTABLE_SECRET_LEN || value == REDACTED {
            return;
        }
        if !self.secrets.contains(&value) {
            self.secrets.push(value);
        }
        self.secrets
            .sort_by_key(|left| std::cmp::Reverse(left.len()));
    }

    /// Returns the number of registered literal secrets.
    #[must_use]
    pub fn secret_count(&self) -> usize {
        self.secrets.len()
    }

    /// Replaces every known secret and armored age block in `input`.
    #[must_use]
    pub fn redact(&self, input: &str) -> String {
        let mut output = input.to_owned();
        for secret in &self.secrets {
            if output.contains(secret) {
                output = output.replace(secret, REDACTED);
            }
        }
        if let Some(pattern) = &self.armored {
            output = pattern.replace_all(&output, REDACTED).into_owned();
        }
        if let Some(pattern) = &self.secret_key {
            output = pattern.replace_all(&output, REDACTED).into_owned();
        }
        output
    }

    /// Recursively redacts every string in a JSON value.
    pub fn redact_value(&self, value: &mut Value) {
        match value {
            Value::String(text) => {
                *text = self.redact(text);
            }
            Value::Array(items) => {
                for item in items {
                    self.redact_value(item);
                }
            }
            Value::Object(map) => {
                for item in map.values_mut() {
                    self.redact_value(item);
                }
            }
            _ => {}
        }
    }

    fn load_env_files(&mut self, layout: &PathLayout) {
        let directory = layout.runtime_stacks_dir();
        let Ok(entries) = std::fs::read_dir(&directory) else {
            return;
        };
        for entry in entries.flatten() {
            let env_path = entry.path().join(".env");
            let Ok(text) = std::fs::read_to_string(&env_path) else {
                continue;
            };
            for line in text.lines() {
                let Some((_, value)) = line.split_once('=') else {
                    continue;
                };
                self.add_env_value(value);
            }
        }
    }

    fn add_env_value(&mut self, raw: &str) {
        let trimmed = raw.trim();
        self.add_secret(trimmed);
        let unquoted = trimmed
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .or_else(|| {
                trimmed
                    .strip_prefix('\'')
                    .and_then(|value| value.strip_suffix('\''))
            });
        if let Some(value) = unquoted {
            self.add_secret(value);
        }
    }

    fn load_identity_and_vault(&mut self, layout: &PathLayout) {
        let identity_path = layout.secrets_dir().join("identity.key");
        let Ok(text) = std::fs::read_to_string(&identity_path) else {
            return;
        };
        self.add_secret(text.trim());
        let Ok(identity) = VaultIdentity::from_secret_key(&text) else {
            return;
        };
        let Ok(vault) = load_vault(layout, &identity) else {
            return;
        };
        for value in vault.admin.values() {
            self.add_secret(value.to_string());
        }
        for stack in vault.stacks.values() {
            for value in stack.values() {
                self.add_secret(value.to_string());
            }
        }
    }

    fn load_secret_files(&mut self, layout: &PathLayout) {
        for path in [layout.vault_path(), layout.totp_path()] {
            if let Ok(text) = std::fs::read_to_string(&path) {
                self.add_secret(text.trim());
            }
        }
    }
}

/// Convenience helper that redacts a single error string.
#[must_use]
pub fn redact_error(redactor: &Redactor, error: &dyn std::error::Error) -> String {
    redactor.redact(&error.to_string())
}

/// Returns true when the given path exists and is a regular file.
#[must_use]
pub fn is_file(path: &Path) -> bool {
    path.is_file()
}
