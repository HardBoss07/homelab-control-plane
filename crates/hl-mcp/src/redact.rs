//! Strict redaction of secret material from every MCP response and error string.

use std::path::Path;

use hl_core::PathLayout;
use hl_secrets::{Redactor as Engine, VaultIdentity, load_vault};

pub use hl_secrets::REDACTED;

/// Redactor preloaded with every secret material registered on this host.
#[derive(Debug, Clone)]
pub struct Redactor {
    engine: Engine,
}

impl Default for Redactor {
    fn default() -> Self {
        Self::new()
    }
}

impl Redactor {
    /// Creates an empty redactor with only pattern based filtering.
    #[must_use]
    pub fn new() -> Self {
        Self {
            engine: Engine::new().with_age_patterns(),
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
        self.engine.add_secret(value);
    }

    /// Returns the number of registered literal secrets.
    #[must_use]
    pub fn secret_count(&self) -> usize {
        self.engine.secret_count()
    }

    /// Replaces every known secret and armored age block in `input`.
    #[must_use]
    pub fn redact(&self, input: &str) -> String {
        self.engine.redact(input)
    }

    /// Recursively redacts every string in a JSON value.
    pub fn redact_value(&self, value: &mut serde_json::Value) {
        self.engine.redact_value(value);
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
        let identity_path = hl_secrets::identity_path(layout);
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
