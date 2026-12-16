use hl_core::PathLayout;
use hl_ipc::ControlClient;

use crate::error::McpResult;
use crate::providers::ActionExecutor;

/// Executes mutating tools through the `homelab-d` local IPC endpoint.
#[derive(Debug, Clone)]
pub struct IpcActionExecutor {
    client: ControlClient,
}

impl Default for IpcActionExecutor {
    fn default() -> Self {
        Self::from_env()
    }
}

impl IpcActionExecutor {
    /// Reads the socket or loopback address from the daemon environment.
    #[must_use]
    pub fn from_env() -> Self {
        Self::new(ControlClient::from_env())
    }

    /// Wraps an explicit control client so callers can inject a custom sink.
    #[must_use]
    pub fn new(client: ControlClient) -> Self {
        Self { client }
    }

    /// Returns the wrapped control client.
    #[must_use]
    pub fn client(&self) -> &ControlClient {
        &self.client
    }
}

impl ActionExecutor for IpcActionExecutor {
    fn reconcile(&self, _layout: &PathLayout, stack: &str) -> McpResult<String> {
        let record = self.client.deploy(stack)?;
        Ok(format!(
            "deployed {} digest {} for stack '{stack}'",
            record.image, record.digest
        ))
    }

    fn backup(&self, _layout: &PathLayout) -> McpResult<String> {
        Ok(self.client.backup()?)
    }
}
