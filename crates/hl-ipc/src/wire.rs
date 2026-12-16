//! Wire-level request and response frames for the local IPC protocol.

use serde::{Deserialize, Serialize};

use crate::error::IpcFailure;
use crate::state::{DaemonState, DeploymentRecord, ReconcileSummary, UpdateOutcome};

/// Protocol version advertised by wire frames.
pub const WIRE_VERSION: u32 = 1;
/// Default Unix domain socket path used by systemd deployments.
pub const DEFAULT_SOCKET_PATH: &str = "/run/homelab-d/homelab-d.sock";
/// Default loopback TCP IPC endpoint used on non-Unix hosts.
pub const DEFAULT_IPC_ADDR: &str = "127.0.0.1:8788";
/// POSIX mode enforced on the Unix IPC socket.
pub const IPC_SOCKET_MODE: u32 = 0o600;

/// Request sent by `hl-cli`, `hl-tui`, or `hl-mcp` over the local socket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "kebab-case")]
pub enum IpcRequest {
    Status,
    Reconcile,
    DeployStack { stack: String },
    UpdateStack { stack: String },
    Rollback { stack: String, actor: String },
    Backup,
}

/// Response returned by the daemon for one request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "kebab-case")]
pub enum IpcResponse {
    Status { state: DaemonState },
    Reconcile { summary: ReconcileSummary },
    Deployed { record: DeploymentRecord },
    Updated { outcome: UpdateOutcome },
    RolledBack { record: DeploymentRecord },
    Backup { detail: String },
    Failed { error: IpcFailure },
}
