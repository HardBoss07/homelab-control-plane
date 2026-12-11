//! Core domain models, manifest validation, filesystem layout, and atomic I/O.

pub mod constants;
pub mod error;
pub mod fs_atomic;
pub mod layout;
pub mod manifest;

pub use constants::{
    BYTES_PER_GIB, BYTES_PER_MIB, DEFAULT_LOG_LINES, MAX_LOG_LINES,
    MIN_REDACTABLE_SECRET_LEN, RANDOM_ID_BYTES, SEVERITY_COLUMN_WIDTH, SHALLOW_CLONE_DEPTH,
    STACK_COLUMN_WIDTH, TAILSCALE_CIDR, TAILSCALE_FIRST_OCTET, TAILSCALE_SECOND_OCTET_MAX,
    TAILSCALE_SECOND_OCTET_MIN,
};
pub use error::{CoreError, CoreResult};
pub use fs_atomic::{atomic_write, atomic_write_secret, atomic_write_str, sha256_hex};
pub use layout::PathLayout;
pub use manifest::Manifest;
pub use manifest::route::{Exposure, RouteConfig};
pub use manifest::stack::{BuildMode, SourceType, StackBackupConfig, StackConfig, VolumeMapping};
pub use manifest::{
    BackupConfig, DEFAULT_RECONCILE_INTERVAL_SECS, IngressConfig, NodeConfig, is_valid_stack_name,
};
