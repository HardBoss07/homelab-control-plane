//! Container health inspection used by the post-deploy health gate.

use std::path::{Path, PathBuf};

use hl_core::{BYTES_PER_MIB, PathLayout, StackConfig};
use hl_docker::{ContainerMetrics, DockerEngine};
use serde::Serialize;

pub use hl_ipc::{
    OsUpdateStatus, REBOOT_REQUIRED_PATH, UPDATES_AVAILABLE_PATH, os_update_status,
    read_os_update_status,
};

use crate::deploy::resolve_invocation;
use crate::error::{DaemonError, DaemonResult};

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
    let mut args = invocation.args_prefix();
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

/// Container health snapshot matching the CLI status summary fields.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ContainerHealth {
    pub name: String,
    pub status: String,
    pub health: Option<String>,
    pub cpu_percent: f64,
    pub memory_mib: u64,
}

/// Health snapshot for one stack.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct StackHealth {
    pub stack: String,
    pub containers: Vec<ContainerHealth>,
    pub error: Option<String>,
}

/// Docker and container health summary for the console endpoints.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HealthSummary {
    pub skipped: bool,
    pub available: bool,
    pub error: Option<String>,
    pub stacks: Vec<StackHealth>,
}

impl HealthSummary {
    /// Builds the placeholder returned when apply skips container starts.
    #[must_use]
    pub fn skipped() -> Self {
        Self {
            skipped: true,
            available: false,
            error: None,
            stacks: Vec::new(),
        }
    }
}

/// Connects to Docker and collects a health summary for the named stacks.
///
/// Docker connection or per-stack metric failures are reported in the summary
/// instead of failing the calling endpoint.
pub async fn collect_health_summary(names: &[String]) -> HealthSummary {
    let engine = match DockerEngine::connect_local() {
        Ok(engine) => engine,
        Err(error) => {
            return HealthSummary {
                skipped: false,
                available: false,
                error: Some(format!("Docker Engine unavailable: {error}")),
                stacks: Vec::new(),
            };
        }
    };
    let mut stacks = Vec::with_capacity(names.len());
    for name in names {
        let entry = match engine.stack_metrics(name).await {
            Ok(metrics) => StackHealth {
                stack: name.clone(),
                containers: metrics.iter().map(container_health).collect(),
                error: None,
            },
            Err(error) => StackHealth {
                stack: name.clone(),
                containers: Vec::new(),
                error: Some(error.to_string()),
            },
        };
        stacks.push(entry);
    }
    HealthSummary {
        skipped: false,
        available: true,
        error: None,
        stacks,
    }
}

fn container_health(metric: &ContainerMetrics) -> ContainerHealth {
    ContainerHealth {
        name: metric.name.clone(),
        status: metric.status.clone(),
        health: metric.health.clone(),
        cpu_percent: metric.cpu_percent,
        memory_mib: metric.memory_bytes / BYTES_PER_MIB,
    }
}

/// Returns the previous Compose snapshot path for rollback when present.
#[must_use]
pub fn rollback_snapshot_path(layout: &PathLayout, stack: &str) -> Option<PathBuf> {
    [
        hl_docker::override_file_path(layout, stack),
        hl_docker::standalone_file_path(layout, stack),
    ]
    .into_iter()
    .find(|target| previous_path(target).is_file())
}

/// Returns the `.previous` sibling path for a Compose file target.
#[must_use]
pub fn previous_path(target: &Path) -> PathBuf {
    let name = target
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("compose.yml");
    target.with_file_name(format!("{name}.previous"))
}
