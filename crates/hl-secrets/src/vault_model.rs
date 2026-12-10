use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};
use zeroize::Zeroize;

use crate::error::SecretsResult;

/// Structured secret vault separating global admin credentials from per-stack values.
#[derive(Default, Clone, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct VaultData {
    /// Global credentials used by the control plane itself.
    pub admin: BTreeMap<String, String>,
    /// Least-privilege secrets grouped by stack name.
    pub stacks: BTreeMap<String, BTreeMap<String, String>>,
}

impl VaultData {
    /// Creates an empty vault.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts an admin credential.
    pub fn set_admin(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.admin.insert(key.into(), value.into());
    }

    /// Returns a copy of an admin credential.
    #[must_use]
    pub fn admin_value(&self, key: &str) -> Option<String> {
        self.admin.get(key).cloned()
    }

    /// Removes an admin credential and returns it.
    pub fn remove_admin(&mut self, key: &str) -> Option<String> {
        self.admin.remove(key)
    }

    /// Inserts a stack secret.
    pub fn set_stack_secret(
        &mut self,
        stack: impl Into<String>,
        key: impl Into<String>,
        value: impl Into<String>,
    ) {
        self.stacks
            .entry(stack.into())
            .or_default()
            .insert(key.into(), value.into());
    }

    /// Returns a copy of a stack secret.
    #[must_use]
    pub fn stack_secret(&self, stack: &str, key: &str) -> Option<String> {
        self.stacks
            .get(stack)
            .and_then(|values| values.get(key))
            .cloned()
    }

    /// Returns the secret map for a stack when it exists.
    #[must_use]
    pub fn stack_values(&self, stack: &str) -> Option<&BTreeMap<String, String>> {
        self.stacks.get(stack)
    }

    /// Removes a stack and all of its secrets.
    pub fn remove_stack(&mut self, stack: &str) -> Option<BTreeMap<String, String>> {
        self.stacks.remove(stack)
    }

    /// Parses a vault from decrypted TOML text.
    pub fn from_toml_str(raw: &str) -> SecretsResult<Self> {
        let data: Self = toml::from_str(raw)?;
        Ok(data)
    }

    /// Serializes the vault to TOML text.
    pub fn to_toml_string(&self) -> SecretsResult<String> {
        let text = toml::to_string(self)?;
        Ok(text)
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct VaultDataFields {
    admin: BTreeMap<String, String>,
    stacks: BTreeMap<String, BTreeMap<String, String>>,
}

impl<'de> Deserialize<'de> for VaultData {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let fields = VaultDataFields::deserialize(deserializer)?;
        Ok(Self {
            admin: fields.admin,
            stacks: fields.stacks,
        })
    }
}

impl fmt::Debug for VaultData {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("VaultData")
            .field("admin_keys", &self.admin.keys().collect::<Vec<_>>())
            .field("stacks", &self.stacks.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Drop for VaultData {
    fn drop(&mut self) {
        for value in self.admin.values_mut() {
            value.zeroize();
        }
        for stack in self.stacks.values_mut() {
            for value in stack.values_mut() {
                value.zeroize();
            }
        }
    }
}
