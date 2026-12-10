use hl_core::{Manifest, PathLayout};
use hl_secrets::VaultData;

use crate::error::{BackupError, BackupResult};
use crate::runner::CommandRunner;
use crate::runtime::{StackBootstrapper, boot_stacks, materialize_runtime};
use crate::snapshot::{BackupCredentials, restic_base};

/// Summary of a completed restore and boot sequence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreReport {
    pub snapshot: String,
    pub boot_order: Vec<String>,
    pub env_files: usize,
}

/// Restores a Restic snapshot into the control plane root.
pub fn restore_snapshot(
    layout: &PathLayout,
    credentials: &BackupCredentials,
    snapshot: Option<&str>,
    runner: &dyn CommandRunner,
) -> BackupResult<String> {
    layout.ensure_base_dirs()?;
    let selector = snapshot.unwrap_or("latest");
    let command = restic_base(credentials)
        .arg("restore")
        .arg(selector)
        .arg("--target")
        .arg(layout.root().to_string_lossy().into_owned());

    let output = runner.run(&command)?;
    if !output.is_success() {
        return Err(BackupError::CommandFailed {
            stack: "<restore>".into(),
            program: "restic".into(),
            detail: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    Ok(selector.to_owned())
}

/// Restores data, rematerializes runtime files, and boots stacks in dependency order.
pub fn bootstrap_restore(
    layout: &PathLayout,
    manifest: &Manifest,
    vault: &VaultData,
    credentials: &BackupCredentials,
    runner: &dyn CommandRunner,
    bootstrapper: &dyn StackBootstrapper,
    snapshot: Option<&str>,
) -> BackupResult<RestoreReport> {
    let snapshot = restore_snapshot(layout, credentials, snapshot, runner)?;
    materialize_runtime(layout, manifest, vault)?;
    let boot_order = boot_stacks(manifest, bootstrapper)?;
    let env_files = manifest
        .stacks
        .keys()
        .filter(|stack| vault.stack_values(stack).is_some())
        .count();

    Ok(RestoreReport {
        snapshot,
        boot_order,
        env_files,
    })
}
