//! Redaction of vault values and credential-looking assignments in log lines.

use hl_core::MIN_REDACTABLE_SECRET_LEN;
use hl_secrets::VaultData;
use zeroize::Zeroizing;

use crate::context::DaemonContext;

const REDACTED: &str = "[REDACTED]";
const SENSITIVE: [&str; 8] = [
    "PASSWORD",
    "PASSWD",
    "TOKEN",
    "SECRET",
    "API_KEY",
    "APIKEY",
    "PRIVATE_KEY",
    "CREDENTIAL",
];

/// Replaces known secret values and masks sensitive `KEY=value` tokens.
pub(super) struct Redactor {
    secrets: Vec<Zeroizing<String>>,
}

impl Redactor {
    /// Collects every admin and stack secret currently in the vault.
    pub(super) fn from_context(context: &DaemonContext) -> Self {
        let mut secrets = Vec::new();
        context
            .with_vault_value(|vault| collect(vault, &mut secrets))
            .unwrap_or_default();
        secrets.sort_by_key(|value| std::cmp::Reverse(value.len()));
        Self { secrets }
    }

    pub(super) fn redact(&self, input: &str) -> String {
        let mut output = input.to_owned();
        for secret in &self.secrets {
            if output.contains(secret.as_str()) {
                output = output.replace(secret.as_str(), REDACTED);
            }
        }
        output
            .split(' ')
            .map(mask_assignment)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn collect(vault: &VaultData, output: &mut Vec<Zeroizing<String>>) {
    for value in vault
        .admin
        .values()
        .chain(vault.stacks.values().flat_map(|stack| stack.values()))
    {
        let value = value.trim();
        if value.len() >= MIN_REDACTABLE_SECRET_LEN
            && value != REDACTED
            && !output.iter().any(|seen| seen.as_str() == value)
        {
            output.push(Zeroizing::new(value.to_owned()));
        }
    }
}

fn mask_assignment(token: &str) -> String {
    let Some((key, value)) = token.split_once('=') else {
        return token.to_owned();
    };
    if value.is_empty() {
        return token.to_owned();
    }
    let upper = key.to_ascii_uppercase();
    if SENSITIVE.iter().any(|marker| upper.contains(marker)) {
        format!("{key}={REDACTED}")
    } else {
        token.to_owned()
    }
}
