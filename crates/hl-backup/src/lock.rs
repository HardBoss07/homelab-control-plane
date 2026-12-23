//! Cross-process mutual exclusion for backup runs.
//!
//! `run_backup` purges the shared staging directory after a verified
//! snapshot, so two overlapping runs can delete dumps another run just
//! staged. The homelab-d daemon serializes its own web handler, scheduler
//! pass, and update pre-backup with an in-process mutex, but `hl-cli backup`
//! runs in a separate process. Every run therefore also acquires an advisory
//! file lock on `runtime/backup.lock`. The kernel releases the lock when the
//! holder exits, so a crashed process never wedges later backups and no stale
//! lockfile reclamation can race a live holder.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Seek, SeekFrom, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use hl_core::PathLayout;

use crate::error::{BackupError, BackupResult};

/// How long a backup run waits for another run to release the lockfile.
pub const LOCK_WAIT_TIMEOUT: Duration = Duration::from_secs(600);

/// Interval between lockfile ownership re-checks while waiting.
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// Guard that owns the backup lockfile until it is dropped.
#[derive(Debug)]
pub struct BackupLock {
    path: PathBuf,
    file: File,
}

impl Drop for BackupLock {
    fn drop(&mut self) {
        // Remove only the inode this guard locked. A waiter can acquire an
        // unlinked inode after release, so every acquire also verifies the
        // path still names its locked file before returning a guard.
        if same_inode(&self.file, &self.path) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

/// Acquires the backup lockfile, waiting up to `timeout` for another run.
pub fn acquire_backup_lock(layout: &PathLayout, timeout: Duration) -> BackupResult<BackupLock> {
    let path = layout.runtime_dir().join("backup.lock");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| BackupError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let started = Instant::now();
    loop {
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .map_err(|source| BackupError::Io {
                path: path.clone(),
                source,
            })?;
        match file.try_lock() {
            Ok(()) => {
                if !same_inode(&file, &path) {
                    drop(file);
                    if started.elapsed() >= timeout {
                        return Err(BackupError::BackupBusy { path });
                    }
                    thread::sleep(POLL_INTERVAL);
                    continue;
                }
                let written = (|| -> std::io::Result<()> {
                    file.set_len(0)?;
                    file.seek(SeekFrom::Start(0))?;
                    writeln!(file, "{}", std::process::id())
                })();
                if let Err(source) = written {
                    if same_inode(&file, &path) {
                        let _ = std::fs::remove_file(&path);
                    }
                    return Err(BackupError::Io {
                        path: path.clone(),
                        source,
                    });
                }
                return Ok(BackupLock { path, file });
            }
            Err(TryLockError::WouldBlock) => {
                drop(file);
                if started.elapsed() >= timeout {
                    return Err(BackupError::BackupBusy { path });
                }
                thread::sleep(POLL_INTERVAL);
            }
            Err(TryLockError::Error(source)) => {
                return Err(BackupError::Io {
                    path: path.clone(),
                    source,
                });
            }
        }
    }
}

/// Returns true when the open file and the path name the same inode.
fn same_inode(file: &File, path: &Path) -> bool {
    let Ok(open) = file.metadata() else {
        return false;
    };
    let Ok(on_disk) = std::fs::metadata(path) else {
        return false;
    };
    open.dev() == on_disk.dev() && open.ino() == on_disk.ino()
}
