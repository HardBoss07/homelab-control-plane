use std::fmt;

use hl_core::{Manifest, PathLayout, StackConfig};
use hl_ingress::write_dynamic;
use hl_secrets::VaultData;

use crate::error::{BackupError, BackupResult};
use crate::runner::{CommandRunner, CommandSpec};

/// Boots one stack after restore.
pub trait StackBootstrapper {
    fn boot(&self, stack: &str) -> BackupResult<()>;
}

/// Materializes scoped `.env` files and the Traefik dynamic configuration.
///
/// Every `.env` file materialized before a failure is unlinked, so a failed
/// bootstrap cannot leave decrypted secrets on `tmpfs`. The primary error
/// propagates unchanged and cleanup failures are ignored.
pub fn materialize_runtime(
    layout: &PathLayout,
    manifest: &Manifest,
    vault: &VaultData,
) -> BackupResult<()> {
    layout.ensure_base_dirs()?;
    let empty = Vec::new();
    let mut materialized: Vec<&str> = Vec::new();
    let mut outcome: BackupResult<()> = Ok(());
    for (stack_name, stack) in &manifest.stacks {
        let keys = if vault.stack_values(stack_name).is_some() {
            &stack.secrets
        } else {
            &empty
        };
        let plan = hl_inspect::stack_env_plan(layout, stack_name, stack, keys);
        if let Err(error) =
            hl_secrets::materialize_stack_service_envs(layout, stack_name, vault, &plan)
        {
            outcome = Err(BackupError::Secrets(error));
            break;
        }
        materialized.push(stack_name.as_str());
    }
    if outcome.is_ok() {
        outcome = write_dynamic(layout, manifest)
            .map_err(BackupError::Ingress)
            .map(|_| ());
    }
    if outcome.is_err() {
        // A partial materialize or a failed dynamic config write must not
        // leave scoped secrets on `tmpfs`. Cleanup failures stay hidden so
        // the primary error remains the actionable one.
        for stack_name in materialized {
            let _ = hl_secrets::remove_stack_env(layout, stack_name);
        }
    }
    outcome
}

/// Orders stacks so database services boot before application services.
#[must_use]
pub fn dependency_order(manifest: &Manifest) -> Vec<String> {
    let mut database = Vec::new();
    let mut applications = Vec::new();
    for (name, stack) in &manifest.stacks {
        if is_database_stack(stack) {
            database.push(name.clone());
        } else {
            applications.push(name.clone());
        }
    }
    database.extend(applications);
    database
}

/// Boots every stack in dependency order and returns the boot order.
///
/// When a stack fails to boot, the scoped `.env` files for every stack in the
/// manifest are unlinked, so a partial boot cannot leave decrypted secrets on
/// `tmpfs` for the stacks that never booted. The primary boot error propagates
/// unchanged and cleanup failures are ignored.
pub fn boot_stacks(
    layout: &PathLayout,
    manifest: &Manifest,
    bootstrapper: &dyn StackBootstrapper,
) -> BackupResult<Vec<String>> {
    let order = dependency_order(manifest);
    let mut failure: Option<BackupError> = None;
    for stack in &order {
        if let Err(error) = bootstrapper.boot(stack) {
            failure = Some(error);
            break;
        }
    }
    if let Some(error) = failure {
        // A partial boot must not leave scoped secrets on `tmpfs`. Removal is
        // idempotent for stacks the bootstrapper already cleaned up and for
        // stacks whose `.env` was never materialized.
        for stack_name in manifest.stacks.keys() {
            let _ = hl_secrets::remove_stack_env(layout, stack_name);
        }
        return Err(error);
    }
    Ok(order)
}

/// Boots stacks by invoking `docker compose` with generated runtime files.
pub struct ComposeBootstrapper<'a> {
    layout: &'a PathLayout,
    manifest: &'a Manifest,
    runner: &'a dyn CommandRunner,
}

impl fmt::Debug for ComposeBootstrapper<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ComposeBootstrapper")
            .field("root", &self.layout.root())
            .finish_non_exhaustive()
    }
}

impl<'a> ComposeBootstrapper<'a> {
    /// Creates a bootstrapper bound to a layout, manifest, and command runner.
    #[must_use]
    pub fn new(
        layout: &'a PathLayout,
        manifest: &'a Manifest,
        runner: &'a dyn CommandRunner,
    ) -> Self {
        Self {
            layout,
            manifest,
            runner,
        }
    }
}

impl StackBootstrapper for ComposeBootstrapper<'_> {
    fn boot(&self, stack: &str) -> BackupResult<()> {
        // The guard unlinks the scoped `.env` on every return path, including
        // the early returns below, so a failed boot cannot leave secrets behind.
        let _env_guard = hl_secrets::StackEnvGuard::new(self.layout.clone(), stack.to_owned());
        if !self.manifest.stacks.contains_key(stack) {
            return Err(BackupError::CommandFailed {
                stack: stack.to_owned(),
                program: "docker".into(),
                detail: "stack is not defined in the manifest".into(),
            });
        }

        let runtime_dir = self.layout.runtime_stack_dir(stack);
        let override_path = runtime_dir.join(hl_core::COMPOSE_OVERRIDE_FILE_NAME);
        let standalone_path = runtime_dir.join(hl_core::COMPOSE_STANDALONE_FILE_NAME);
        let source_dir = self.layout.stack_source_dir(stack);

        let mut command = CommandSpec::new("docker").arg("compose").arg("-f");
        if override_path.is_file() {
            let upstream = hl_inspect::find_compose_file(&source_dir);
            let Some(upstream) = upstream else {
                return Err(BackupError::CommandFailed {
                    stack: stack.to_owned(),
                    program: "docker".into(),
                    detail: "upstream Compose file is missing".into(),
                });
            };
            command = command
                .arg(upstream.to_string_lossy().into_owned())
                .arg("-f")
                .arg(override_path.to_string_lossy().into_owned());
        } else {
            command = command.arg(standalone_path.to_string_lossy().into_owned());
        }
        command = command
            .arg("up")
            .args(hl_core::COMPOSE_UP_FLAGS.iter().copied());

        let outcome = self.runner.run(&command);
        let cleanup = hl_secrets::remove_stack_env(self.layout, stack);
        match outcome {
            Ok(output) if output.is_success() => {
                cleanup?;
                Ok(())
            }
            Ok(output) => Err(BackupError::CommandFailed {
                stack: stack.to_owned(),
                program: "docker".into(),
                detail: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            }),
            Err(source) => Err(source),
        }
    }
}

fn is_database_stack(stack: &StackConfig) -> bool {
    stack
        .image
        .as_deref()
        .is_some_and(|image| hl_inspect::DatabaseEngine::from_image(image).is_some())
}
