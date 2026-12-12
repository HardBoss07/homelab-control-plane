//! Container health inspection used by the post-deploy health gate.

use hl_core::{PathLayout, StackConfig};
use serde::{Deserialize, Serialize};

use crate::deploy::resolve_invocation;
use crate::error::{DaemonError, DaemonResult};

/// Marker file created by apt when a reboot is required.
pub const REBOOT_REQUIRED_PATH: &str = "/var/run/reboot-required";
/// update-notifier file listing installable updates, when present.
pub const UPDATES_AVAILABLE_PATH: &str = "/var/lib/update-notifier/updates-available";

/// Host OS update visibility for unprivileged operators.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OsUpdateStatus {
    pub reboot_required: bool,
    pub pending_updates: Option<u32>,
    pub security_updates: Option<u32>,
}

/// Reads host OS update state from the standard system paths.
#[must_use]
pub fn os_update_status() -> OsUpdateStatus {
    read_os_update_status(std::path::Path::new("/"))
}

/// Reads host OS update state beneath `root`, which keeps tests unprivileged.
#[must_use]
pub fn read_os_update_status(root: &std::path::Path) -> OsUpdateStatus {
    let reboot_required = root
        .join(REBOOT_REQUIRED_PATH.trim_start_matches('/'))
        .is_file();
    let updates =
        std::fs::read_to_string(root.join(UPDATES_AVAILABLE_PATH.trim_start_matches('/'))).ok();
    let (pending_updates, security_updates) = updates
        .as_deref()
        .map(parse_updates_available)
        .unwrap_or_default();
    OsUpdateStatus {
        reboot_required,
        pending_updates,
        security_updates,
    }
}

fn parse_updates_available(text: &str) -> (Option<u32>, Option<u32>) {
    let mut pending = None;
    let mut security = None;
    for line in text.lines() {
        let number = line
            .split_whitespace()
            .next()
            .and_then(|token| token.parse::<u32>().ok());
        if line.contains("security") {
            security = security.or(number);
        } else if pending.is_none() {
            pending = number;
        }
    }
    (pending, security)
}

/// Health verdict for one stack at a point in time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthStatus {
    pub healthy: bool,
    pub detail: String,
}

impl HealthStatus {
    /// Builds a passing verdict with an explanatory detail.
    #[must_use]
    pub fn healthy(detail: impl Into<String>) -> Self {
        Self {
            healthy: true,
            detail: detail.into(),
        }
    }

    /// Builds a failing verdict with an explanatory detail.
    #[must_use]
    pub fn unhealthy(detail: impl Into<String>) -> Self {
        Self {
            healthy: false,
            detail: detail.into(),
        }
    }
}

/// Inspects the stack container through Docker and classifies its state.
pub async fn docker_health(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
) -> DaemonResult<HealthStatus> {
    let invocation = resolve_invocation(layout, stack_name, stack);
    let mut args = vec![
        "compose".to_owned(),
        "--project-name".to_owned(),
        invocation.project,
    ];
    for file in &invocation.files {
        args.push("-f".to_owned());
        args.push(file.display().to_string());
    }
    if let Some(env_file) = &invocation.env_file {
        args.push("--env-file".to_owned());
        args.push(env_file.display().to_string());
    }
    args.extend(["ps".to_owned(), "-q".to_owned()]);

    let output = tokio::process::Command::new("docker")
        .args(&args)
        .current_dir(&invocation.workdir)
        .output()
        .await
        .map_err(|source| DaemonError::Ipc(format!("failed to run docker compose ps: {source}")))?;
    if !output.status.success() {
        return Ok(HealthStatus::unhealthy("docker compose ps failed"));
    }
    let containers: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    if containers.is_empty() {
        return Ok(HealthStatus::unhealthy("no container is running"));
    }

    let format = "{{.Name}}|{{.State.Status}}|{{if .State.Health}}{{.State.Health.Status}}{{end}}";
    let mut args = vec![
        "inspect".to_owned(),
        "--format".to_owned(),
        format.to_owned(),
    ];
    args.extend(containers);
    let inspect = tokio::process::Command::new("docker")
        .args(&args)
        .output()
        .await
        .map_err(|source| DaemonError::Ipc(format!("failed to run docker inspect: {source}")))?;
    if !inspect.status.success() {
        return Ok(HealthStatus::unhealthy("docker inspect failed"));
    }

    Ok(classify_inspect_output(&String::from_utf8_lossy(
        &inspect.stdout,
    )))
}

/// Classifies `docker inspect` output with one `name|state|health` line per container.
#[must_use]
pub fn classify_inspect_output(stdout: &str) -> HealthStatus {
    let mut details = Vec::new();
    let mut all_healthy = true;
    for line in stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        let mut parts = line.splitn(3, '|');
        let name = parts.next().unwrap_or("").trim();
        let state = parts.next().unwrap_or("").trim();
        let health = parts.next().unwrap_or("").trim();
        let healthy = state == "running" && (health.is_empty() || health == "healthy");
        all_healthy &= healthy;
        let health = if health.is_empty() { "-" } else { health };
        details.push(format!("{name}: state={state} health={health}"));
    }
    if details.is_empty() {
        return HealthStatus::unhealthy("no container is running");
    }
    let detail = details.join(", ");
    if all_healthy {
        HealthStatus::healthy(detail)
    } else {
        HealthStatus::unhealthy(detail)
    }
}
