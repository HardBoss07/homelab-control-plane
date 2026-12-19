use hl_core::{Manifest, PathLayout};
use hl_secrets::{VaultData, remove_stack_env};
use serde::{Deserialize, Serialize};

use crate::error::{BackupError, BackupResult};
use crate::runner::CommandRunner;
use crate::runtime::{StackBootstrapper, boot_stacks, materialize_runtime};
use crate::snapshot::{BackupCredentials, restic_base, run_checked};

/// Tag applied to automated snapshots taken before a per-stack restore.
pub const SAFETY_TAG: &str = "homelab-safety";

/// One Restic snapshot entry shown to operators.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotInfo {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub short_id: String,
    #[serde(default)]
    pub time: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub paths: Vec<String>,
}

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
    let runtime = (|| -> BackupResult<Vec<String>> {
        materialize_runtime(layout, manifest, vault)?;
        boot_stacks(manifest, bootstrapper)
    })();
    let boot_order = match runtime {
        Ok(order) => order,
        Err(error) => {
            // A partial materialize or a failing boot must not leave scoped
            // `.env` files on `tmpfs`. Removal is idempotent for stacks that
            // were never materialized or already cleaned up by the bootstrapper.
            for stack_name in manifest.stacks.keys() {
                let _ = remove_stack_env(layout, stack_name);
            }
            return Err(error);
        }
    };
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

/// Lists repository snapshots in the order Restic reports them.
pub fn list_snapshots(
    credentials: &BackupCredentials,
    runner: &dyn CommandRunner,
) -> BackupResult<Vec<SnapshotInfo>> {
    let command = restic_base(credentials).args(["snapshots", "--json"]);
    let output = runner.run(&command)?;
    if !output.is_success() {
        return Err(BackupError::SnapshotUnverified(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|error| BackupError::SnapshotUnverified(error.to_string()))
}

/// Snapshots one stack's data directory and tags it as a pre-restore safety copy.
pub fn safety_snapshot(
    layout: &PathLayout,
    stack: &str,
    credentials: &BackupCredentials,
    runner: &dyn CommandRunner,
) -> BackupResult<String> {
    let data = layout.stack_data_dir(stack).to_string_lossy().into_owned();
    let command = restic_base(credentials)
        .arg("backup")
        .arg(data)
        .arg("--tag")
        .arg(SAFETY_TAG)
        .arg("--tag")
        .arg(stack);
    run_checked(runner, &command, stack)?;
    Ok(format!("{SAFETY_TAG}:{stack}"))
}

/// Restores only one stack's data directory from a repository snapshot.
pub fn restore_stack(
    layout: &PathLayout,
    stack: &str,
    credentials: &BackupCredentials,
    snapshot: Option<&str>,
    runner: &dyn CommandRunner,
) -> BackupResult<String> {
    let data = layout.stack_data_dir(stack).to_string_lossy().into_owned();
    let selector = snapshot.unwrap_or("latest").to_owned();
    let command = restic_base(credentials)
        .arg("restore")
        .arg(&selector)
        .arg("--target")
        .arg(layout.root().to_string_lossy().into_owned())
        .arg("--include")
        .arg(data);
    run_checked(runner, &command, stack)?;
    Ok(selector)
}
