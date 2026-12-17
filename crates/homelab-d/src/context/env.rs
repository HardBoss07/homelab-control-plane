//! Scoped `.env` materialization for stack deployments.

use hl_core::{PathLayout, StackConfig};
use hl_secrets::VaultData;

use crate::error::DaemonResult;

/// Writes `/run/homelab-d/env/<stack>.env` with the stack's available scoped secrets.
pub(super) fn materialize(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
    vault: Option<&VaultData>,
) -> DaemonResult<()> {
    let empty = VaultData::new();
    let data = vault.unwrap_or(&empty);
    let available = data.stack_values(stack_name);
    let keys: Vec<String> = stack
        .secrets
        .iter()
        .filter(|key| available.is_some_and(|values| values.contains_key(key.as_str())))
        .cloned()
        .collect();
    hl_secrets::materialize_stack_env(layout, stack_name, data, &keys)?;
    Ok(())
}
