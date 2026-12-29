//! Control daemon: atomic state, webhooks, drift reconciliation, and backups.

pub mod audit;
pub mod clock;
pub mod context;
pub mod deploy;
pub mod error;
pub mod git_sync;
pub mod health;
pub mod ipc;
pub mod net;
pub mod notify;
pub mod scheduler;
pub mod state;
pub mod web;
pub mod webhook;

pub use audit::{AuditEvent, AuditKind, AuditLogger};
pub use context::{CloudflareRuntime, DaemonContext, UpdateOutcome};
pub use deploy::{DeployOutcome, DockerDeployer, StackDeployer, pinned_image};
pub use error::{DaemonError, DaemonResult};
pub use git_sync::{checkout, fast_forward};
pub use health::{HealthStatus, OsUpdateStatus, os_update_status, read_os_update_status};
pub use ipc::{IpcRequest, IpcResponse, request, serve_stream};
pub use scheduler::{
    ReconcileSummary, backup_pass, reconcile_pass, spawn, update_pass, verify_pass,
};
pub use state::{DaemonState, DeploymentRecord, MAX_DEPLOYMENTS_PER_STACK, TriggerSource};
pub use web::{WebState, health_router, mark_shutting_down, router as web_router};
pub use webhook::{matching_stacks, router, verify_signature};
