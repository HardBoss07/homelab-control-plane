//! Deterministic pre-backup hooks, Restic snapshots, and boot-after-restore orchestration.

pub mod error;
pub mod restore;
pub mod runner;
pub mod runtime;
pub mod snapshot;

pub use error::{BackupError, BackupResult};
pub use restore::{RestoreReport, bootstrap_restore, restore_snapshot};
pub use runner::{CommandOutput, CommandRunner, CommandSpec, SystemRunner};
pub use runtime::{
    ComposeBootstrapper, StackBootstrapper, boot_stacks, dependency_order, materialize_runtime,
};
pub use snapshot::{
    BackupCredentials, BackupReport, purge_staging, restic_base, run_backup, run_retention,
};
