//! Core domain models, manifest validation, filesystem layout, and atomic I/O.

pub mod error;
pub mod fs_atomic;
pub mod layout;
pub mod manifest;

pub use error::{CoreError, CoreResult};
pub use fs_atomic::{atomic_write, atomic_write_secret, atomic_write_str, sha256_hex};
pub use layout::PathLayout;
pub use manifest::Manifest;
pub use manifest::route::{Exposure, RouteConfig};
pub use manifest::stack::{BuildMode, SourceType, StackBackupConfig, StackConfig, VolumeMapping};
pub use manifest::{BackupConfig, IngressConfig, NodeConfig, is_valid_stack_name};
