//! Redaction of vault values and credential-looking assignments in log lines.

use hl_secrets::{Redactor as Engine, VaultData};
use zeroize::Zeroizing;

use crate::context::DaemonContext;

/// Redactor that masks vault secrets and sensitive assignments in log lines.
pub(super) struct Redactor {
    engine: Engine,
}

impl Redactor {
    /// Collects every admin and stack secret currently in the vault.
    pub(super) fn from_context(context: &DaemonContext) -> Self {
        let mut redactor = Self {
            engine: Engine::new().with_assignment_masking(),
        };
        let mut secrets = Vec::new();
        context
            .with_vault_value(|vault| collect(vault, &mut secrets))
            .unwrap_or_default();
        for secret in secrets {
            redactor.engine.add_secret(secret.as_str());
        }
        redactor
    }

    pub(super) fn redact(&self, input: &str) -> String {
        self.engine.redact(input)
    }
}

fn collect(vault: &VaultData, output: &mut Vec<Zeroizing<String>>) {
    for value in vault
        .admin
        .values()
        .chain(vault.stacks.values().flat_map(|stack| stack.values()))
    {
        let value = value.trim();
        if !value.is_empty() {
            output.push(Zeroizing::new(value.to_owned()));
        }
    }
}
