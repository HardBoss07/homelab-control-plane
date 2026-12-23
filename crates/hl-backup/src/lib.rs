//! Deterministic pre-backup hooks, Restic snapshots, and boot-after-restore orchestration.

pub mod error;
pub mod lock;
pub mod restore;
pub mod runner;
pub mod runtime;
pub mod snapshot;
pub mod verify;

pub use error::{BackupError, BackupResult};
pub use lock::{BackupLock, LOCK_WAIT_TIMEOUT, acquire_backup_lock};
pub use restore::{
    RestoreReport, SAFETY_TAG, SnapshotInfo, bootstrap_restore, list_snapshots, restore_snapshot,
    restore_stack, safety_snapshot,
};
pub use runner::{
    CommandOutput, CommandRunner, CommandSpec, OUTPUT_TAIL_LIMIT_BYTES, SystemRunner,
};
pub use runtime::{
    ComposeBootstrapper, StackBootstrapper, boot_stacks, dependency_order, materialize_runtime,
};
pub use snapshot::{
    BackupCredentials, BackupReport, purge_staging, restic_base, run_backup, run_retention,
};
pub use verify::{VERIFY_DATA_SUBSET, VerifyReport, run_integrity_check};
