use crate::error::{BackupError, BackupResult};
use crate::runner::CommandRunner;
use crate::snapshot::{BackupCredentials, restic_base, run_checked};

/// Fraction of repository data read by the weekly integrity check.
pub const VERIFY_DATA_SUBSET: &str = "5%";

/// Result of one `restic check` verification pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyReport {
    pub snapshots: usize,
}

/// Runs `restic check --read-data-subset=5%` and counts repository snapshots.
pub fn run_integrity_check(
    credentials: &BackupCredentials,
    runner: &dyn CommandRunner,
) -> BackupResult<VerifyReport> {
    let check = restic_base(credentials)
        .arg("check")
        .arg(format!("--read-data-subset={VERIFY_DATA_SUBSET}"));
    run_checked(runner, &check, "<verify>")?;

    let list = restic_base(credentials).args(["snapshots", "--json"]);
    let output = runner.run(&list)?;
    if !output.is_success() {
        return Err(BackupError::CommandFailed {
            stack: "<verify>".to_owned(),
            program: list.program.clone(),
            detail: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    let snapshots: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout)
        .map_err(|error| BackupError::SnapshotUnverified(error.to_string()))?;
    Ok(VerifyReport {
        snapshots: snapshots.len(),
    })
}
