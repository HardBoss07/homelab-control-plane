//! Shared IPC contract coverage across wire types, client, state, audit, host, rollback,
//! and daemon errors.

#[path = "ipc_contract/audit.rs"]
mod audit;
#[path = "ipc_contract/client.rs"]
mod client;
#[path = "ipc_contract/daemon_errors.rs"]
mod daemon_errors;
#[path = "ipc_contract/host.rs"]
mod host;
#[path = "ipc_contract/rollback.rs"]
mod rollback;
#[path = "ipc_contract/state.rs"]
mod state;
#[path = "ipc_contract/stream.rs"]
mod stream;
#[path = "ipc_contract/wire.rs"]
mod wire;
