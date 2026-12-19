use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};
use zeroize::Zeroizing;

use crate::error::SecretsResult;

/// Structured secret vault separating global admin credentials from per-stack values.
///
/// Values are wrapped in `Zeroizing` so every copy is wiped when dropped.
#[derive(Default, Clone, PartialEq, Eq, Serialize)]
#[serde(default)]
pub struct VaultData {
    /// Global credentials used by the control plane itself.
    pub admin: BTreeMap<String, Zeroizing<String>>,
    /// Least-privilege secrets grouped by stack name.
    pub stacks: BTreeMap<String, BTreeMap<String, Zeroizing<String>>>,
}

impl VaultData {
    /// Creates an empty vault.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts an admin credential.
    pub fn set_admin(&mut self, key: impl Into<String>, value: impl Into<String>) {
        self.admin.insert(key.into(), Zeroizing::new(value.into()));
    }

    /// Borrows an admin credential.
    #[must_use]
    pub fn admin_value(&self, key: &str) -> Option<&str> {
        self.admin.get(key).map(|value| value.as_str())
    }

    /// Borrows an admin credential with declared, uppercase, and lowercase lookup.
    ///
    /// This tolerates vault keys saved with a different case from the manifest
    /// key name while preserving the exact declared spelling as first priority.
    #[must_use]
    pub fn admin_value_case_tolerant(&self, key: &str) -> Option<&str> {
        self.admin_value(key)
            .or_else(|| self.admin_value(&key.to_ascii_uppercase()))
            .or_else(|| self.admin_value(&key.to_ascii_lowercase()))
    }

    /// Removes an admin credential and returns it.
    pub fn remove_admin(&mut self, key: &str) -> Option<Zeroizing<String>> {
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
            .insert(key.into(), Zeroizing::new(value.into()));
    }

    /// Borrows a stack secret.
    #[must_use]
    pub fn stack_secret(&self, stack: &str, key: &str) -> Option<&str> {
        self.stacks
            .get(stack)
            .and_then(|values| values.get(key))
            .map(|value| value.as_str())
    }

    /// Returns the secret map for a stack when it exists.
    #[must_use]
    pub fn stack_values(&self, stack: &str) -> Option<&BTreeMap<String, Zeroizing<String>>> {
        self.stacks.get(stack)
    }

    /// Removes a stack and all of its secrets.
    pub fn remove_stack(&mut self, stack: &str) -> Option<BTreeMap<String, Zeroizing<String>>> {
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
            admin: fields
                .admin
                .into_iter()
                .map(|(key, value)| (key, Zeroizing::new(value)))
                .collect(),
            stacks: fields
                .stacks
                .into_iter()
                .map(|(stack, values)| {
                    let values = values
                        .into_iter()
                        .map(|(key, value)| (key, Zeroizing::new(value)))
                        .collect();
                    (stack, values)
                })
                .collect(),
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
