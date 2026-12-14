//! Injectable data sources and action sinks used by the MCP server.

use std::path::PathBuf;

use hl_core::PathLayout;
use serde::Serialize;

use crate::error::{McpError, McpResult};

mod docker;
mod ipc;
pub use docker::{ComposeLogProvider, DockerStatsProvider, parse_cpu_percent, parse_memory_bytes};
pub use ipc::IpcActionExecutor;

/// Normalized container health and resource usage.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ContainerStat {
    pub stack: String,
    pub container: String,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<String>,
    pub cpu_percent: f64,
    pub memory_bytes: u64,
}

/// Live container metric source. Production wires this to `hl-docker`.
pub trait StatsProvider: Send + Sync + std::fmt::Debug {
    /// Returns metrics for the requested stacks. An empty slice means all stacks.
    fn stats(&self, stacks: &[String]) -> McpResult<Vec<ContainerStat>>;
}

/// Deterministic provider used by tests and offline diagnostics.
#[derive(Debug, Clone, Default)]
pub struct StaticStatsProvider {
    stats: Vec<ContainerStat>,
}

impl StaticStatsProvider {
    /// Creates a provider from a fixed metric set.
    #[must_use]
    pub fn new(stats: Vec<ContainerStat>) -> Self {
        Self { stats }
    }
}

impl StatsProvider for StaticStatsProvider {
    fn stats(&self, stacks: &[String]) -> McpResult<Vec<ContainerStat>> {
        if stacks.is_empty() {
            return Ok(self.stats.clone());
        }
        Ok(self
            .stats
            .iter()
            .filter(|stat| stacks.contains(&stat.stack))
            .cloned()
            .collect())
    }
}

/// Recent log line source as `(stack, raw_line)` pairs.
pub trait LogProvider: Send + Sync + std::fmt::Debug {
    /// Returns up to `lines` recent lines for one stack or all stacks.
    fn recent(&self, stack: Option<&str>, lines: usize) -> McpResult<Vec<(String, String)>>;
}

/// Reads per-stack log files from `runtime/logs/<stack>.log`.
#[derive(Debug, Clone)]
pub struct FileLogProvider {
    directory: PathBuf,
}

impl FileLogProvider {
    /// Creates a provider rooted at the standard runtime log directory.
    #[must_use]
    pub fn for_layout(layout: &PathLayout) -> Self {
        Self {
            directory: layout.runtime_dir().join("logs"),
        }
    }

    /// Creates a provider reading from an explicit directory.
    #[must_use]
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
        }
    }

    fn read_stack(&self, stack: &str, lines: usize) -> McpResult<Vec<(String, String)>> {
        if !hl_core::is_valid_stack_name(stack) {
            return Err(McpError::InvalidArguments(format!(
                "invalid stack name '{stack}'"
            )));
        }
        let path = self.directory.join(format!("{stack}.log"));
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => return Err(McpError::Io { path, source }),
        };
        let mut collected: Vec<String> = text.lines().map(str::to_owned).collect();
        let keep = lines.min(collected.len());
        let start = collected.len().saturating_sub(keep);
        collected.drain(..start);
        Ok(collected
            .into_iter()
            .map(|line| (stack.to_owned(), line))
            .collect())
    }
}

impl LogProvider for FileLogProvider {
    fn recent(&self, stack: Option<&str>, lines: usize) -> McpResult<Vec<(String, String)>> {
        if let Some(stack) = stack {
            return self.read_stack(stack, lines);
        }
        let entries = match std::fs::read_dir(&self.directory) {
            Ok(entries) => entries,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => {
                return Err(McpError::Io {
                    path: self.directory.clone(),
                    source,
                });
            }
        };
        let mut stacks: Vec<String> = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                (path.extension().and_then(|ext| ext.to_str()) == Some("log"))
                    .then(|| {
                        path.file_stem()
                            .and_then(|stem| stem.to_str())
                            .map(str::to_owned)
                    })
                    .flatten()
            })
            .collect();
        stacks.sort();
        let mut output = Vec::new();
        for stack in stacks {
            output.extend(self.read_stack(&stack, lines)?);
        }
        Ok(output)
    }
}

/// Side effects executed only after TOTP verification succeeds.
pub trait ActionExecutor: Send + Sync + std::fmt::Debug {
    /// Reconciles one stack and returns a human-readable result detail.
    fn reconcile(&self, layout: &PathLayout, stack: &str) -> McpResult<String>;

    /// Triggers a backup pass and returns a human-readable result detail.
    fn backup(&self, layout: &PathLayout) -> McpResult<String>;
}

/// Default executor that records intent without touching the host.
///
/// Only used by tests and offline diagnostics. Production wiring uses
/// [`IpcActionExecutor`].
#[derive(Debug, Default)]
pub struct PassiveActionExecutor;

impl ActionExecutor for PassiveActionExecutor {
    fn reconcile(&self, _layout: &PathLayout, stack: &str) -> McpResult<String> {
        Ok(format!("reconcile requested for stack '{stack}'"))
    }

    fn backup(&self, _layout: &PathLayout) -> McpResult<String> {
        Ok("backup requested for all stacks".to_owned())
    }
}
