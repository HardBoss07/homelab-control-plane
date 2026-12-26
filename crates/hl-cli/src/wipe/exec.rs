//! Wipe executor and the host operations it drives.

use std::path::Path;

use super::cloudflare::CloudflareCleanupReport;
use super::error::WipeError;
use super::model::{DockerStack, ManagedProject, SystemdAction, UNIT_NAME, WipeOptions, WipePlan};
use super::paths::{validate_plan_paths, validate_root};

/// Result of one host operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpOutcome {
    /// The operation changed the host.
    Done,
    /// The resource was already absent; nothing to do.
    AlreadyAbsent,
}

/// Result of one host operation, with a printable failure message.
pub type OpResult = Result<OpOutcome, String>;

/// Host operations and Docker probes used by the planner and executor.
///
/// Tests implement this trait with a recording mock. The production
/// implementation is [`super::host::SystemHost`].
pub trait WipeHost {
    /// Compose projects discovered from Docker labels under the root.
    fn managed_projects(&self) -> Vec<ManagedProject> {
        Vec::new()
    }

    /// Container names attached to a Docker network.
    fn network_attachments(&self, _network: &str) -> Vec<String> {
        Vec::new()
    }

    /// Docker volumes owned by one Compose project.
    fn project_volumes(&self, _project: &str) -> Vec<String> {
        Vec::new()
    }

    /// Container names owned by one Compose project.
    fn project_containers(&self, _project: &str) -> Vec<String> {
        Vec::new()
    }

    /// Stops a systemd unit.
    fn stop_unit(&mut self, unit: &str) -> OpResult;
    /// Disables a systemd unit at boot.
    fn disable_unit(&mut self, unit: &str) -> OpResult;
    /// Reloads the systemd manager configuration.
    fn daemon_reload(&mut self) -> OpResult;
    /// Removes a file, symlink, or directory tree.
    fn remove_path(&mut self, path: &Path) -> OpResult;
    /// Runs `docker compose down` for one tracked project.
    fn compose_down(&mut self, stack: &DockerStack, remove_volumes: bool) -> OpResult;
    /// Removes a Docker network.
    fn remove_network(&mut self, network: &str) -> OpResult;
}

/// Outcome of an executed wipe.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WipeReport {
    /// True when the plan was only inspected.
    pub dry_run: bool,
    /// Actions that changed the host.
    pub performed: Vec<String>,
    /// Actions skipped because the resource was already absent.
    pub skipped: Vec<String>,
    /// Actions that failed. A wipe keeps going to remove as much as possible.
    pub failures: Vec<String>,
    /// Items the wipe deliberately preserved.
    pub preserved: Vec<String>,
    /// Optional Cloudflare cleanup outcome when the operator opted in.
    pub cloudflare: Option<CloudflareCleanupReport>,
}

impl WipeReport {
    fn record(&mut self, label: String, result: OpResult) {
        match result {
            Ok(OpOutcome::Done) => self.performed.push(label),
            Ok(OpOutcome::AlreadyAbsent) => self.skipped.push(label),
            Err(message) => self.failures.push(format!("{label}: {message}")),
        }
    }
}

/// Validates the exact phrase and the final acknowledgment.
pub fn validate_confirmation(plan: &WipePlan, options: &WipeOptions) -> Result<(), WipeError> {
    let Some(phrase) = options.confirm.as_deref() else {
        return Err(WipeError::MissingConfirmation);
    };
    if phrase.trim() != plan.confirmation_phrase {
        return Err(WipeError::ConfirmationMismatch {
            expected: plan.confirmation_phrase.clone(),
        });
    }
    if !options.acknowledged {
        return Err(WipeError::MissingAcknowledgement);
    }
    Ok(())
}

/// Executes a plan in the safe order: daemon, unit, credential, containers,
/// network, then state directories.
pub fn execute(
    plan: &WipePlan,
    options: &WipeOptions,
    host: &mut dyn WipeHost,
) -> Result<WipeReport, WipeError> {
    validate_root(&plan.root)?;
    validate_plan_paths(plan)?;

    let mut report = WipeReport {
        dry_run: options.dry_run,
        preserved: plan
            .preserved_items
            .iter()
            .map(|item| item.label.clone())
            .collect(),
        ..WipeReport::default()
    };
    if options.dry_run {
        return Ok(report);
    }

    validate_confirmation(plan, options)?;

    for action in &plan.systemd_actions {
        let label = action.label();
        let result = match action {
            SystemdAction::StopDaemon => host.stop_unit(UNIT_NAME),
            SystemdAction::DisableDaemon => host.disable_unit(UNIT_NAME),
            SystemdAction::RemoveUnit(path) | SystemdAction::RemoveDropIns(path) => {
                host.remove_path(path)
            }
            SystemdAction::DaemonReload => host.daemon_reload(),
        };
        report.record(label, result);
    }

    for path in &plan.credential_files {
        let label = format!("remove credential {}", path.display());
        let result = host.remove_path(path);
        report.record(label, result);
    }

    for stack in &plan.docker_stacks {
        let label = format!("docker compose down {} ({:?})", stack.project, stack.origin);
        let result = host.compose_down(stack, plan.include_volumes);
        report.record(label, result);
    }

    if plan.network.remove {
        let label = format!("remove network {}", plan.network.name);
        let result = host.remove_network(&plan.network.name);
        report.record(label, result);
    }

    for path in &plan.paths_to_delete {
        let label = format!("remove {}", path.display());
        let result = host.remove_path(path);
        report.record(label, result);
    }

    Ok(report)
}
