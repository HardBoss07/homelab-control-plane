use hl_core::PathLayout;
use homelab_d::ipc::{IpcRequest, IpcResponse};

use crate::error::{McpError, McpResult};
use crate::providers::ActionExecutor;

#[derive(Debug, Clone)]
enum IpcEndpoint {
    #[cfg(unix)]
    Unix(std::path::PathBuf),
    Tcp(String),
}

/// Executes mutating tools by calling the `homelab-d` local IPC endpoint.
#[derive(Debug, Clone)]
pub struct IpcActionExecutor {
    endpoint: IpcEndpoint,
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
        #[cfg(unix)]
        {
            let path = std::env::var("HOMELAB_D_SOCKET")
                .unwrap_or_else(|_| homelab_d::ipc::DEFAULT_SOCKET_PATH.to_owned());
            Self {
                endpoint: IpcEndpoint::Unix(std::path::PathBuf::from(path)),
            }
        }
        #[cfg(not(unix))]
        {
            let address = std::env::var("HOMELAB_D_IPC_ADDR")
                .unwrap_or_else(|_| homelab_d::ipc::DEFAULT_IPC_ADDR.to_owned());
            Self {
                endpoint: IpcEndpoint::Tcp(address),
            }
        }
    }

    fn call(&self, request: IpcRequest) -> McpResult<IpcResponse> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| McpError::Provider(format!("IPC runtime failed: {error}")))?;
        runtime.block_on(async {
            #[cfg(unix)]
            if let IpcEndpoint::Unix(path) = &self.endpoint {
                let stream = homelab_d::ipc::connect_unix(path)
                    .await
                    .map_err(|error| McpError::Provider(error.to_string()))?;
                return homelab_d::ipc::request(stream, &request)
                    .await
                    .map_err(|error| McpError::Provider(error.to_string()));
            }
            #[cfg(unix)]
            let address = match &self.endpoint {
                IpcEndpoint::Tcp(address) => address,
                IpcEndpoint::Unix(_) => {
                    return Err(McpError::Provider(
                        "Unix IPC endpoint was not handled".into(),
                    ));
                }
            };
            #[cfg(not(unix))]
            let IpcEndpoint::Tcp(address) = &self.endpoint;
            let address = address.parse().map_err(|error| {
                McpError::Provider(format!("invalid IPC address '{address}': {error}"))
            })?;
            let stream = homelab_d::ipc::connect_tcp(address)
                .await
                .map_err(|error| McpError::Provider(error.to_string()))?;
            homelab_d::ipc::request(stream, &request)
                .await
                .map_err(|error| McpError::Provider(error.to_string()))
        })
    }
}

impl ActionExecutor for IpcActionExecutor {
    fn reconcile(&self, _layout: &PathLayout, stack: &str) -> McpResult<String> {
        let response = self.call(IpcRequest::DeployStack {
            stack: stack.to_owned(),
        })?;
        match response {
            IpcResponse::Deployed { record } => Ok(format!(
                "deployed {} digest {} for stack '{stack}'",
                record.image, record.digest
            )),
            IpcResponse::Error { message } => Err(McpError::Provider(message)),
            other => Err(McpError::Provider(format!(
                "unexpected IPC response: {other:?}"
            ))),
        }
    }

    fn backup(&self, _layout: &PathLayout) -> McpResult<String> {
        match self.call(IpcRequest::Backup)? {
            IpcResponse::Backup { detail } => Ok(detail),
            IpcResponse::Error { message } => Err(McpError::Provider(message)),
            other => Err(McpError::Provider(format!(
                "unexpected IPC response: {other:?}"
            ))),
        }
    }
}
