//! Operator rollback: pin the recorded digest, rewrite the stack Compose
//! file for the rolled back deployment, and optionally restart the stack.

use std::fs;
use std::path::{Path, PathBuf};

use hl_core::{BuildMode, PathLayout, StackConfig, atomic_write, atomic_write_str};
use hl_docker::{ComposeStrategy, override_file_path, render_compose_yaml, standalone_file_path};
use hl_secrets::StackEnvGuard;

use crate::audit::{AuditEvent, AuditKind};
use crate::context::DaemonContext;
use crate::deploy::pinned_image;
use crate::error::{DaemonError, DaemonResult};
use crate::state::DeploymentRecord;

impl DaemonContext {
    /// Rolls a stack back to its last recorded digest.
    ///
    /// Checks out the recorded local commit or pins the recorded image digest,
    /// then renders and atomically writes the Compose file for that
    /// deployment. A strategy change removes the other strategy's stale Compose
    /// file and snapshot so exactly one layout remains on disk. With `no_start`
    /// true the stack is pinned without starting containers or materializing
    /// a scoped `.env`.
    pub async fn rollback_stack(
        &self,
        stack_name: &str,
        actor: &str,
        no_start: bool,
    ) -> DaemonResult<DeploymentRecord> {
        let lock = self.stack_lock(stack_name).await;
        let _guard = lock.lock().await;
        let stack = self.load_stack(stack_name).await?;
        let target = {
            let state = self.state.lock().await;
            state
                .rollback_target(stack_name)
                .or_else(|| state.previous_record(stack_name))
                .cloned()
        }
        .ok_or_else(|| {
            DaemonError::Ipc(format!(
                "stack '{stack_name}' has no previous deployment to roll back to"
            ))
        })?;

        // Materialize the scoped `.env` before any mutation so a vault
        // failure cannot leave git or Compose half-rolled-back. The guard
        // stays bound until this function returns so the Compose run sees
        // the materialized file.
        let _env_guard: Option<StackEnvGuard> = if no_start {
            None
        } else {
            Some(
                self.materialize_guarded_env_blocking(stack_name, &stack)
                    .await?,
            )
        };

        self.pin_rollback_compose(stack_name, &stack, &target)
            .await?;

        if no_start {
            let mut record = target.clone();
            if !matches!(stack.build_mode, BuildMode::Local) {
                record.image = pinned_image(&target);
            }
            self.audit.append(
                &AuditEvent::new(
                    AuditKind::Rollback,
                    Some(stack_name.to_owned()),
                    format!(
                        "manual rollback pinned {} digest {} without starting containers",
                        record.image, record.digest
                    ),
                )
                .with_actor(actor),
            )?;
            return Ok(record);
        }

        let record = self.redeploy(stack_name, &stack, &target).await?;
        self.audit.append(
            &AuditEvent::new(
                AuditKind::Rollback,
                Some(stack_name.to_owned()),
                format!(
                    "manual rollback to {} digest {}",
                    record.image, record.digest
                ),
            )
            .with_actor(actor),
        )?;
        Ok(record)
    }

    async fn pin_rollback_compose(
        &self,
        stack_name: &str,
        stack: &StackConfig,
        target: &DeploymentRecord,
    ) -> DaemonResult<()> {
        let mut reverted = stack.clone();
        if matches!(stack.build_mode, BuildMode::Local) {
            crate::git_sync::checkout(&self.layout, stack_name, &target.digest).await?;
        } else {
            reverted.image = Some(pinned_image(target));
        }
        let (strategy, yaml) = render_compose_yaml(&self.layout, stack_name, &reverted)?;
        let path = match strategy {
            ComposeStrategy::Override => override_file_path(&self.layout, stack_name),
            ComposeStrategy::Standalone => standalone_file_path(&self.layout, stack_name),
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|source| DaemonError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        write_rollback_compose(&self.layout, stack_name, &path, &yaml)?;
        Ok(())
    }
}

/// Atomically writes the rendered Compose file and removes the stale Compose
/// artifact of the other strategy, including its `.previous` snapshot, so a
/// strategy switch leaves exactly one live layout on disk.
fn write_rollback_compose(
    layout: &PathLayout,
    stack_name: &str,
    rendered_path: &Path,
    yaml: &str,
) -> DaemonResult<()> {
    let stale_path = other_strategy_path(layout, stack_name, rendered_path);
    let stale_previous = crate::health::previous_path(&stale_path);
    let rendered_snapshot = snapshot_file(rendered_path)?;
    let stale_snapshot = snapshot_file(&stale_path)?;

    let outcome = (|| -> DaemonResult<()> {
        atomic_write_str(rendered_path, yaml)?;
        remove_if_exists(&stale_path)?;
        remove_if_exists(&stale_previous)?;
        Ok(())
    })();
    if outcome.is_err() {
        let _ = restore_file(rendered_path, rendered_snapshot.as_deref());
        let _ = restore_file(&stale_path, stale_snapshot.as_deref());
    }
    outcome
}

/// Returns the Compose file path of the strategy that did not render.
fn other_strategy_path(layout: &PathLayout, stack_name: &str, rendered_path: &Path) -> PathBuf {
    if rendered_path == override_file_path(layout, stack_name) {
        standalone_file_path(layout, stack_name)
    } else {
        override_file_path(layout, stack_name)
    }
}

fn snapshot_file(path: &Path) -> DaemonResult<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(contents) => Ok(Some(contents)),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(DaemonError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn remove_if_exists(path: &Path) -> DaemonResult<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(DaemonError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}

fn restore_file(path: &Path, snapshot: Option<&[u8]>) -> DaemonResult<()> {
    match snapshot {
        Some(contents) => atomic_write(path, contents)?,
        None => match fs::remove_file(path) {
            Ok(()) => {}
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => {}
            Err(source) => {
                return Err(DaemonError::Io {
                    path: path.to_path_buf(),
                    source,
                });
            }
        },
    }
    Ok(())
}
