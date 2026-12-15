//! Core domain models, manifest validation, filesystem layout, and atomic I/O.

pub mod constants;
pub mod error;
pub mod fs_atomic;
pub mod host;
pub mod layout;
pub mod manifest;
pub mod validation;

pub use constants::{
    BYTES_PER_GIB, BYTES_PER_MIB, DEFAULT_LOG_LINES, JOURNAL_ARCHIVE_SUFFIX, JOURNAL_FILE_NAME,
    JOURNAL_MAX_BYTES, MAX_LOG_LINES, MAX_LOG_SEARCH_LEN, MAX_LOG_WINDOW_LEN, MIN_LOG_WINDOW_LEN,
    MIN_REDACTABLE_SECRET_LEN, RANDOM_ID_BYTES, SEVERITY_COLUMN_WIDTH, SHALLOW_CLONE_DEPTH,
    STACK_COLUMN_WIDTH, TAILSCALE_CIDR, TAILSCALE_FIRST_OCTET, TAILSCALE_SECOND_OCTET_MAX,
    TAILSCALE_SECOND_OCTET_MIN,
};
pub use error::{CoreError, CoreResult};
pub use fs_atomic::{atomic_write, atomic_write_secret, atomic_write_str, sha256_hex};
pub use host::user_uid_gid;
pub use layout::{DEFAULT_RUNTIME_ENV_DIR, PathLayout, RUNTIME_ENV_DIR_MODE, SECRETS_DIR_MODE};
pub use manifest::Manifest;
pub use manifest::route::{Exposure, RouteConfig};
pub use manifest::stack::{
    BuildMode, DEFAULT_HEALTH_TIMEOUT_SECS, SourceType, StackBackupConfig, StackConfig, UpdateMode,
    UpdatePolicy, VolumeMapping,
};
pub use manifest::{
    BackupConfig, DEFAULT_ADMIN_SUBDOMAIN, DEFAULT_RECONCILE_INTERVAL_SECS, IngressConfig,
    NodeConfig, is_valid_stack_name,
};
