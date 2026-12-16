//! Shared IPC contract between `homelab-d`, `hl-cli`, `hl-tui`, and `hl-mcp`.
//!
//! This leaf crate owns the wire types, durable daemon state, audit journal,
//! wall-clock helper, and synchronous control client. It depends only on
//! `hl-core` so consumers share one contract without compiling the daemon,
//! Docker, Cloudflare, or secrets stacks.

pub mod audit;
pub mod client;
pub mod clock;
pub mod error;
pub mod state;
pub mod wire;

pub use audit::{AuditEvent, AuditKind, AuditLogger};
#[cfg(unix)]
pub use client::connect_unix;
pub use client::{ControlClient, ControlSink, SocketSink, connect_tcp, request};
pub use clock::now_unix;
pub use error::{IpcError, IpcFailure, StorageError, StorageResult};
pub use state::{
    DaemonState, DeploymentRecord, MAX_DEPLOYMENTS_PER_STACK, ReconcileSummary, TriggerSource,
    UpdateOutcome,
};
pub use wire::{
    DEFAULT_IPC_ADDR, DEFAULT_SOCKET_PATH, IPC_SOCKET_MODE, IpcRequest, IpcResponse, WIRE_VERSION,
};
