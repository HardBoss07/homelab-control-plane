//! RAII guard that removes a stack scoped `.env` directory when it goes out of scope.

use hl_core::PathLayout;

use crate::service_env::remove_stack_env;

/// Removes the materialized per-stack runtime env directory when dropped.
///
/// Deploy and restore flows materialize scoped `.env` files under the runtime
/// environment directory before Compose starts. Errors and cancellation must
/// not leave decrypted secrets on `tmpfs`. The production deployer already
/// unlinks the file after a successful Compose run, so a guard drop that
/// finds no file is a no-op.
#[derive(Debug)]
pub struct StackEnvGuard {
    layout: PathLayout,
    stack_name: String,
}

impl StackEnvGuard {
    /// Binds a guard to the scoped `.env` file for `stack_name`.
    #[must_use]
    pub fn new(layout: PathLayout, stack_name: impl Into<String>) -> Self {
        Self {
            layout,
            stack_name: stack_name.into(),
        }
    }
}

impl Drop for StackEnvGuard {
    fn drop(&mut self) {
        let _ = remove_stack_env(&self.layout, &self.stack_name);
    }
}
