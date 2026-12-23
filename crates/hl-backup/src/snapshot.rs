use std::fmt;
use std::path::Path;

use hl_core::{Manifest, PathLayout, atomic_write_secret};
use zeroize::Zeroizing;

use crate::error::{BackupError, BackupResult};
use crate::lock::{LOCK_WAIT_TIMEOUT, acquire_backup_lock};
use crate::runner::{CommandRunner, CommandSpec};

mod env_parse;

/// Restic repository URL and password loaded from the admin vault.
#[derive(Clone)]
pub struct BackupCredentials {
    pub repository: String,
    pub password: Zeroizing<String>,
}

impl BackupCredentials {
    /// Builds credentials and rejects empty values.
    pub fn new(repository: impl Into<String>, password: impl Into<String>) -> BackupResult<Self> {
        let repository = repository.into();
        let password = Zeroizing::new(password.into());
        if repository.trim().is_empty() {
            return Err(BackupError::MissingCredential("restic repository".into()));
        }
        if password.is_empty() {
            return Err(BackupError::MissingCredential("restic password".into()));
        }
        Ok(Self {
            repository,
            password,
        })
    }
}

impl fmt::Debug for BackupCredentials {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BackupCredentials")
            .field("repository", &self.repository)
            .field("password", &"<redacted>")
            .finish()
    }
}

/// Summary of a completed backup run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupReport {
    pub stacks_hooked: Vec<String>,
    pub staging_purged: bool,
    pub pruned: bool,
}

/// Runs pre-hooks, snapshots data and staging, purges staging, and prunes old snapshots.
pub fn run_backup(
    layout: &PathLayout,
    manifest: &Manifest,
    credentials: &BackupCredentials,
    runner: &dyn CommandRunner,
) -> BackupResult<BackupReport> {
    layout.ensure_base_dirs()?;
    // Every entry point (hl-cli, the web handler, the scheduler, and the
    // update pre-backup) funnels through here, so the lockfile serializes
    // staging purge across processes on top of any in-process mutex.
    let _lock = acquire_backup_lock(layout, LOCK_WAIT_TIMEOUT)?;
    let mut stacks_hooked = Vec::new();

    for (stack, config) in &manifest.stacks {
        let Some(hook) = config
            .backup
            .as_ref()
            .and_then(|backup| backup.pre_hook.as_deref())
            .filter(|hook| !hook.trim().is_empty())
        else {
            continue;
        };

        let _env_guard = hl_secrets::StackEnvGuard::new(layout.clone(), stack.clone());
        let staging = layout.stack_staging_dir(stack);
        std::fs::create_dir_all(&staging).map_err(|source| BackupError::Io {
            path: staging.clone(),
            source,
        })?;
        let command = CommandSpec::new("sh")
            .args(["-c", hook])
            .env("STAGING_DIR", path_string(&staging))
            .env("COMPOSE_PROJECT_NAME", stack.clone());
        let command = with_stack_env(command, layout, stack)?;
        let output = runner.run(&command)?;
        if !output.is_success() {
            return Err(BackupError::PreHookFailed(stack.clone()));
        }

        let directory = layout.stack_staging_dir(stack);
        std::fs::create_dir_all(&directory).map_err(|source| BackupError::Io {
            path: directory.clone(),
            source,
        })?;
        atomic_write_secret(&directory.join("pre_hook.sql"), &output.stdout)?;
        stacks_hooked.push(stack.clone());
    }

    let backup = restic_base(credentials)
        .arg("backup")
        .arg(path_string(&layout.data_dir()))
        .arg(path_string(&layout.staging_dir()));
    run_checked(runner, &backup, "<all>")?;
    verify_snapshot(runner, credentials)?;

    purge_staging(layout)?;
    let pruned = run_retention(manifest, credentials, runner)?;

    Ok(BackupReport {
        stacks_hooked,
        staging_purged: true,
        pruned,
    })
}

/// Builds a restic command with repository and password injected via environment.
#[must_use]
pub fn restic_base(credentials: &BackupCredentials) -> CommandSpec {
    CommandSpec::new("restic")
        .env("RESTIC_REPOSITORY", credentials.repository.clone())
        .env("RESTIC_PASSWORD", credentials.password.as_str().to_owned())
}

/// Removes all staged dumps after a verified snapshot.
pub fn purge_staging(layout: &PathLayout) -> BackupResult<()> {
    let staging = layout.staging_dir();
    if staging.exists() {
        std::fs::remove_dir_all(&staging).map_err(|source| BackupError::Io {
            path: staging.clone(),
            source,
        })?;
    }
    std::fs::create_dir_all(&staging).map_err(|source| BackupError::Io {
        path: staging,
        source,
    })
}

/// Runs `restic forget --prune` with the manifest retention policy.
pub fn run_retention(
    manifest: &Manifest,
    credentials: &BackupCredentials,
    runner: &dyn CommandRunner,
) -> BackupResult<bool> {
    let Some(policy) = manifest.backup.as_ref() else {
        return Ok(false);
    };
    if !policy.enabled {
        return Ok(false);
    }

    let command = restic_base(credentials).arg("forget").arg("--prune").args([
        "--keep-daily".to_owned(),
        policy.keep_daily.to_string(),
        "--keep-weekly".to_owned(),
        policy.keep_weekly.to_string(),
        "--keep-monthly".to_owned(),
        policy.keep_monthly.to_string(),
    ]);
    run_checked(runner, &command, "<retention>")?;
    Ok(true)
}

pub(crate) fn run_checked(
    runner: &dyn CommandRunner,
    command: &CommandSpec,
    stack: &str,
) -> BackupResult<()> {
    let output = runner.run_bounded(command)?;
    if output.is_success() {
        Ok(())
    } else {
        Err(BackupError::CommandFailed {
            stack: stack.to_owned(),
            program: command.program.clone(),
            detail: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        })
    }
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Adds the stack's materialized `.env` values to a pre-hook command and unlinks
/// the file before the hook runs.
fn with_stack_env(
    mut command: CommandSpec,
    layout: &PathLayout,
    stack: &str,
) -> BackupResult<CommandSpec> {
    let env_path = layout.stack_env_file(stack);
    let Ok(text) = std::fs::read_to_string(env_path) else {
        return Ok(command);
    };
    command.env.extend(env_parse::parse_env(&text));
    hl_secrets::remove_stack_env(layout, stack)?;
    Ok(command)
}

/// Confirms Restic reports at least one snapshot before staging is purged.
fn verify_snapshot(
    runner: &dyn CommandRunner,
    credentials: &BackupCredentials,
) -> BackupResult<()> {
    let command = restic_base(credentials).args(["snapshots", "--latest", "1", "--json"]);
    let output = runner.run(&command)?;
    if !output.is_success() {
        return Err(BackupError::SnapshotUnverified(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    let snapshots: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout)
        .map_err(|error| BackupError::SnapshotUnverified(error.to_string()))?;
    if snapshots.is_empty() {
        return Err(BackupError::SnapshotUnverified(
            "no snapshot reported after backup".into(),
        ));
    }
    Ok(())
}
