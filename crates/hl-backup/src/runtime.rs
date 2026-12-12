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
pub fn materialize_runtime(
    layout: &PathLayout,
    manifest: &Manifest,
    vault: &VaultData,
) -> BackupResult<()> {
    layout.ensure_base_dirs()?;
    let empty = Vec::new();
    for (stack_name, stack) in &manifest.stacks {
        let keys = if vault.stack_values(stack_name).is_some() {
            &stack.secrets
        } else {
            &empty
        };
        hl_secrets::materialize_stack_env(layout, stack_name, vault, keys)?;
    }
    write_dynamic(layout, manifest)?;
    Ok(())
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
pub fn boot_stacks(
    manifest: &Manifest,
    bootstrapper: &dyn StackBootstrapper,
) -> BackupResult<Vec<String>> {
    let order = dependency_order(manifest);
    for stack in &order {
        bootstrapper.boot(stack)?;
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
        if !self.manifest.stacks.contains_key(stack) {
            return Err(BackupError::CommandFailed {
                stack: stack.to_owned(),
                program: "docker".into(),
                detail: "stack is not defined in the manifest".into(),
            });
        }

        let runtime_dir = self.layout.runtime_stack_dir(stack);
        let override_path = runtime_dir.join("compose.override.yml");
        let standalone_path = runtime_dir.join("compose.yml");
        let source_dir = self.layout.stack_source_dir(stack);

        let mut command = CommandSpec::new("docker").arg("compose").arg("-f");
        if override_path.is_file() {
            let upstream = [
                "docker-compose.yml",
                "docker-compose.yaml",
                "compose.yml",
                "compose.yaml",
            ]
            .iter()
            .map(|name| source_dir.join(name))
            .find(|path| path.is_file());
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
        command = command.args(["up", "-d", "--remove-orphans"]);

        let output = self.runner.run(&command)?;
        if output.is_success() {
            hl_secrets::remove_stack_env(self.layout, stack)?;
            Ok(())
        } else {
            Err(BackupError::CommandFailed {
                stack: stack.to_owned(),
                program: "docker".into(),
                detail: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            })
        }
    }
}

fn is_database_stack(stack: &StackConfig) -> bool {
    stack.image.as_deref().and_then(hl_inspect_engine).is_some()
}

fn hl_inspect_engine(image: &str) -> Option<()> {
    let name = image
        .split('@')
        .next()
        .unwrap_or(image)
        .rsplit('/')
        .next()
        .unwrap_or(image)
        .split(':')
        .next()
        .unwrap_or(image);
    let is_database = ["postgres", "mysql", "mariadb", "redis"]
        .iter()
        .any(|engine| name.starts_with(engine));
    is_database.then_some(())
}
