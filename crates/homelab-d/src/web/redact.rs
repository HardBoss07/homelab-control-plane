//! Redaction of vault values and credential-looking assignments in log lines.

use std::os::unix::fs::MetadataExt;
use std::time::SystemTime;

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
        build_from_context(context).unwrap_or_else(|_| Self::empty())
    }

    fn empty() -> Self {
        Self {
            engine: Engine::new().with_assignment_masking(),
        }
    }

    pub(super) fn redact(&self, input: &str) -> String {
        self.engine.redact(input)
    }
}

fn build_from_context(context: &DaemonContext) -> crate::error::DaemonResult<Redactor> {
    let mut secrets = Vec::new();
    context.with_vault_value(|vault| collect(vault, &mut secrets))?;
    let mut redactor = Redactor::empty();
    for secret in secrets {
        redactor.engine.add_secret(secret.as_str());
    }
    Ok(redactor)
}

/// Metadata identity used to rebuild a stream redactor only after vault writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct VaultStamp {
    modified: Option<SystemTime>,
    len: u64,
    dev: u64,
    ino: u64,
}

/// Stream redactor cache refreshed from vault metadata without per-line decrypts.
pub(super) struct RedactorCache {
    redactor: Redactor,
    stamp: Option<Option<VaultStamp>>,
}

impl Default for RedactorCache {
    fn default() -> Self {
        Self {
            redactor: Redactor::empty(),
            stamp: None,
        }
    }
}

impl RedactorCache {
    pub(super) fn new(context: &DaemonContext) -> Self {
        let mut cache = Self::default();
        cache.refresh(context);
        cache
    }

    pub(super) fn redactor(&self) -> &Redactor {
        &self.redactor
    }

    /// Rebuilds the redactor only when the vault file identity changed.
    pub(super) fn refresh(&mut self, context: &DaemonContext) -> bool {
        let stamp = vault_stamp(context);
        if self.stamp.as_ref() == Some(&stamp) {
            return false;
        }
        match build_from_context(context) {
            Ok(redactor) => {
                self.redactor = redactor;
                self.stamp = Some(stamp);
                true
            }
            Err(error) => {
                if stamp.is_none() {
                    // A missing vault is an expected idle state. Remember the
                    // absence so each poll tick does not retry and warn.
                    self.stamp = Some(None);
                }
                tracing::warn!(%error, "failed to refresh log redactor after vault change");
                false
            }
        }
    }
}

fn vault_stamp(context: &DaemonContext) -> Option<VaultStamp> {
    let metadata = std::fs::metadata(context.layout().vault_path()).ok()?;
    Some(VaultStamp {
        modified: metadata.modified().ok(),
        len: metadata.len(),
        dev: metadata.dev(),
        ino: metadata.ino(),
    })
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
