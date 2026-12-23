//! Backup context accessors: the process-wide serialization lock and the
//! injected Restic command runner.

use std::sync::Arc;

use hl_backup::CommandRunner;
use tokio::sync::Mutex;

use super::DaemonContext;

impl DaemonContext {
    /// Returns the lock that serializes every backup run in this process.
    ///
    /// The operator console handler, the scheduler backup pass, and the
    /// update pre-backup all take this lock so two runs never race the
    /// staging directory purge.
    pub(crate) fn backup_lock(&self) -> &Mutex<()> {
        &self.backup_lock
    }

    /// Returns the Restic command runner used for backup operations.
    pub(crate) fn backup_runner(&self) -> &Arc<dyn CommandRunner> {
        &self.backup_runner
    }
}
