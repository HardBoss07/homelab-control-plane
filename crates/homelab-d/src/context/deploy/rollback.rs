//! Operator rollback: restore the previous Compose snapshot, pin the recorded
//! digest, and optionally restart the stack.

use std::fs;
use std::path::Path;

use hl_core::{BuildMode, PathLayout, StackConfig, atomic_write, atomic_write_str};
use hl_docker::{ComposeStrategy, override_file_path, render_compose_yaml, standalone_file_path};

use crate::audit::{AuditEvent, AuditKind};
use crate::context::DaemonContext;
use crate::deploy::pinned_image;
use crate::error::{DaemonError, DaemonResult};
use crate::state::DeploymentRecord;

impl DaemonContext {
    /// Rolls a stack back to its last recorded digest.
    ///
    /// Mirrors `hl-cli rollback`: check out the recorded local commit or pin
    /// the recorded image digest, render the Compose file, restore any
    /// `.previous` snapshot on a strategy path change, and write the rendered
    /// Compose file atomically. With `no_start` true the stack is pinned
    /// without starting containers or materializing a scoped `.env`.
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
        let reverted = self
            .pin_rollback_compose(stack_name, &stack, &target)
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

        let _env_guard = self
            .materialize_guarded_env_blocking(stack_name, &reverted)
            .await?;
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
    ) -> DaemonResult<StackConfig> {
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
        restore_previous_compose(&self.layout, stack_name, &path, &yaml)?;
        Ok(reverted)
    }
}

fn restore_previous_compose(
    layout: &PathLayout,
    stack_name: &str,
    rendered_path: &Path,
    yaml: &str,
) -> DaemonResult<()> {
    let restore_target = crate::health::rollback_snapshot_path(layout, stack_name)
        .filter(|target| target != rendered_path);
    let restore_contents = match &restore_target {
        Some(target) => Some(
            fs::read(crate::health::previous_path(target)).map_err(|source| DaemonError::Io {
                path: crate::health::previous_path(target),
                source,
            })?,
        ),
        None => None,
    };
    let rendered_snapshot = snapshot_file(rendered_path)?;
    let restore_snapshot = match &restore_target {
        Some(target) => Some(snapshot_file(target)?),
        None => None,
    };

    let outcome = (|| -> DaemonResult<()> {
        if let (Some(target), Some(contents)) = (&restore_target, &restore_contents) {
            atomic_write(target, contents)?;
        }
        atomic_write_str(rendered_path, yaml)?;
        Ok(())
    })();
    if outcome.is_err() {
        let _ = restore_file(rendered_path, rendered_snapshot.as_deref());
        if let (Some(target), Some(snapshot)) = (&restore_target, restore_snapshot.as_ref()) {
            let _ = restore_file(target, snapshot.as_deref());
        }
    }
    outcome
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
