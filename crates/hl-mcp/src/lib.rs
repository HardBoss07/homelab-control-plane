//! Model Context Protocol server exposing read-only diagnostics and audited actions.

pub mod actions;
pub mod error;
pub mod identity;
pub mod providers;
pub mod redact;
pub mod server;
pub mod tools;

pub use error::{McpError, McpResult};
pub use identity::{TOTP_ACCOUNT, load_identity, load_seed, totp_issuer, verify_totp};
pub use providers::{
    ActionExecutor, ComposeLogProvider, ContainerStat, DockerStatsProvider, FileLogProvider,
    IpcActionExecutor, LogProvider, PassiveActionExecutor, StaticStatsProvider, StatsProvider,
    parse_cpu_percent, parse_memory_bytes,
};
pub use redact::{REDACTED, Redactor};
pub use server::{McpServer, PROTOCOL_VERSION};
