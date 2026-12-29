//! Scoped `.env` materialization for stack deployments and lifecycle actions.

use std::sync::Arc;

use hl_core::{PathLayout, StackConfig};
use hl_secrets::{StackEnvGuard, VaultData};

use super::DaemonContext;
use crate::error::{DaemonError, DaemonResult};

/// Writes `/run/homelab-d/env/<stack>/<service>.env` with each service's scoped secrets
/// and binds a guard that unlinks the file when the deploy flow ends or is cancelled.
fn materialize_guarded_secrets(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
    vault: Option<&VaultData>,
) -> Result<StackEnvGuard, hl_secrets::SecretsError> {
    let empty = VaultData::new();
    let data = vault.unwrap_or(&empty);
    let available = data.stack_values(stack_name);
    let keys: Vec<String> = stack
        .secrets
        .iter()
        .filter(|key| available.is_some_and(|values| values.contains_key(key.as_str())))
        .cloned()
        .collect();
    let plan = hl_inspect::stack_env_plan(layout, stack_name, stack, &keys);
    hl_secrets::materialize_stack_service_envs(layout, stack_name, data, &plan)?;
    Ok(StackEnvGuard::new(layout.clone(), stack_name.to_owned()))
}

fn materialize_guarded(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
    vault: Option<&VaultData>,
) -> DaemonResult<StackEnvGuard> {
    Ok(materialize_guarded_secrets(
        layout, stack_name, stack, vault,
    )?)
}

async fn materialize_on_worker(
    layout: PathLayout,
    stack_name: String,
    stack: StackConfig,
    vault: Option<Arc<VaultData>>,
) -> DaemonResult<StackEnvGuard> {
    tokio::task::spawn_blocking(move || {
        materialize_guarded(&layout, &stack_name, &stack, vault.as_deref())
    })
    .await
    .map_err(|error| DaemonError::Task(error.to_string()))?
}

impl DaemonContext {
    /// Materializes the stack scoped `.env` from the context vault and returns
    /// the cleanup guard.
    ///
    /// Ephemeral contexts decrypt the vault inside this call, so async callers
    /// must invoke it on a blocking worker.
    pub(crate) fn materialize_guarded_env(
        &self,
        stack_name: &str,
        stack: &StackConfig,
    ) -> DaemonResult<StackEnvGuard> {
        self.with_vault_value(|vault| {
            materialize_guarded(&self.layout, stack_name, stack, Some(vault))
        })?
    }

    /// Runs `materialize_guarded_env` on a blocking worker for async callers.
    pub(crate) async fn materialize_guarded_env_blocking(
        &self,
        stack_name: &str,
        stack: &StackConfig,
    ) -> DaemonResult<StackEnvGuard> {
        let layout = self.layout.clone();
        let stack_name = stack_name.to_owned();
        let stack = stack.clone();
        // Clone the shared vault handle, not the decrypted payload; the
        // worker borrows the vault through the Arc.
        if let Some(vault) = self.vault.clone() {
            return materialize_on_worker(layout, stack_name, stack, Some(vault)).await;
        }
        if !self.ephemeral {
            return materialize_on_worker(layout, stack_name, stack, None).await;
        }
        tokio::task::spawn_blocking(move || {
            hl_secrets::with_vault(&layout, |vault| {
                materialize_guarded_secrets(&layout, &stack_name, &stack, Some(vault))
            })
            .map_err(DaemonError::from)
        })
        .await
        .map_err(|error| DaemonError::Task(error.to_string()))?
    }
}
