//! Strict redaction of secret material from every MCP response and error string.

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
        // Materialized scoped env files live at runtime_env_dir()/<stack>/<service>.env.
        // Scan one directory level deep so per-service files are registered.
        let directory = layout.runtime_env_dir();
        self.load_env_dir(&directory, 0);
    }

    fn load_env_dir(&mut self, directory: &std::path::Path, depth: usize) {
        let Ok(entries) = std::fs::read_dir(directory) else {
            return;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            let path = entry.path();
            if file_type.is_dir() && depth < 1 {
                self.load_env_dir(&path, depth + 1);
                continue;
            }
            if !file_type.is_file() {
                continue;
            }
            let is_env_file = path
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| ext == "env");
            if !is_env_file {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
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
