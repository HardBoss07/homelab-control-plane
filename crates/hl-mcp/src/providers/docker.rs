//! Live Docker-backed providers for container metrics and Compose stack logs.

mod parse;

use std::path::PathBuf;
use std::process::Command;

use hl_core::PathLayout;

use parse::{health_from_status, parse_ps_line, parse_stats_output};
pub use parse::{parse_cpu_percent, parse_memory_bytes};

use super::{ContainerStat, LogProvider, StatsProvider};
use crate::error::{McpError, McpResult};

const DOCKER: &str = "docker";
const PS_FORMAT: &str =
    "{{.ID}}|{{.Names}}|{{.State}}|{{.Status}}|{{.Label \"com.docker.compose.project\"}}";
const STATS_FORMAT: &str = "{{.ID}}|{{.CPUPerc}}|{{.MemUsage}}";

/// Container metric source backed by `docker ps` and `docker stats`.
#[derive(Debug, Clone)]
pub struct DockerStatsProvider {
    program: String,
}

impl Default for DockerStatsProvider {
    fn default() -> Self {
        Self {
            program: DOCKER.to_owned(),
        }
    }
}

impl DockerStatsProvider {
    /// Creates a provider that calls the `docker` executable on `PATH`.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Overrides the executable name, primarily for tests.
    #[must_use]
    pub fn with_program(program: impl Into<String>) -> Self {
        Self {
            program: program.into(),
        }
    }

    fn stats_for(&self, stacks: &[String]) -> McpResult<Vec<ContainerStat>> {
        let listing = run(
            &self.program,
            &[
                "ps".to_owned(),
                "--all".to_owned(),
                "--no-trunc".to_owned(),
                "--format".to_owned(),
                PS_FORMAT.to_owned(),
            ],
        )?;
        let mut containers = Vec::new();
        for line in listing.lines() {
            let Some((id, name, state, status, project)) = parse_ps_line(line) else {
                continue;
            };
            if stacks.is_empty() || stacks.iter().any(|stack| stack == project) {
                containers.push((id, project.to_owned(), name, state, status));
            }
        }

        let running: Vec<String> = containers
            .iter()
            .filter(|(_, _, _, state, _)| *state == "running")
            .map(|(id, _, _, _, _)| (*id).to_owned())
            .collect();
        let usage = if running.is_empty() {
            Vec::new()
        } else {
            let mut args = vec![
                "stats".to_owned(),
                "--no-stream".to_owned(),
                "--no-trunc".to_owned(),
                "--format".to_owned(),
                STATS_FORMAT.to_owned(),
            ];
            args.extend(running);
            parse_stats_output(&run(&self.program, &args)?)
        };

        Ok(containers
            .into_iter()
            .map(|(id, stack, container, status, raw_status)| {
                let (cpu_percent, memory_bytes) = usage
                    .iter()
                    .find(|sample| sample.0 == id)
                    .map_or((0.0, 0), |sample| sample.1);
                ContainerStat {
                    stack,
                    container: container.to_owned(),
                    status: status.to_owned(),
                    health: health_from_status(raw_status),
                    cpu_percent,
                    memory_bytes,
                }
            })
            .collect())
    }
}

impl StatsProvider for DockerStatsProvider {
    fn stats(&self, stacks: &[String]) -> McpResult<Vec<ContainerStat>> {
        self.stats_for(stacks)
    }
}

/// Stack log source backed by `docker compose logs`.
#[derive(Debug, Clone)]
pub struct ComposeLogProvider {
    layout: PathLayout,
    stacks: Vec<String>,
    program: String,
}

impl ComposeLogProvider {
    /// Creates a provider for the given manifest stacks.
    #[must_use]
    pub fn for_stacks(layout: &PathLayout, stacks: impl IntoIterator<Item = String>) -> Self {
        Self {
            layout: layout.clone(),
            stacks: stacks.into_iter().collect(),
            program: DOCKER.to_owned(),
        }
    }

    /// Overrides the executable name, primarily for tests.
    #[must_use]
    pub fn with_program(mut self, program: impl Into<String>) -> Self {
        self.program = program.into();
        self
    }

    fn read_stack(&self, stack: &str, lines: usize) -> McpResult<Vec<(String, String)>> {
        if !hl_core::is_valid_stack_name(stack) {
            return Err(McpError::InvalidArguments(format!(
                "invalid stack name '{stack}'"
            )));
        }
        let mut args = vec![
            "compose".to_owned(),
            "--project-name".to_owned(),
            stack.to_owned(),
        ];
        if let Some(env_file) = hl_log::existing_runtime_env(&self.layout, stack) {
            args.push("--env-file".to_owned());
            args.push(env_file.display().to_string());
        }
        if let Some(compose) = compose_file(&self.layout.runtime_stack_dir(stack)) {
            args.push("-f".to_owned());
            args.push(compose.display().to_string());
        }
        args.extend([
            "logs".to_owned(),
            "--no-color".to_owned(),
            "--tail".to_owned(),
            lines.to_string(),
        ]);
        let output = run(&self.program, &args)?;
        Ok(output
            .lines()
            .map(|line| (stack.to_owned(), line.to_owned()))
            .collect())
    }
}

impl LogProvider for ComposeLogProvider {
    fn recent(&self, stack: Option<&str>, lines: usize) -> McpResult<Vec<(String, String)>> {
        if let Some(stack) = stack {
            return self.read_stack(stack, lines);
        }
        let mut output = Vec::new();
        for stack in &self.stacks {
            output.extend(self.read_stack(stack, lines)?);
        }
        Ok(output)
    }
}

fn run(program: &str, args: &[String]) -> McpResult<String> {
    let output = Command::new(program)
        .args(args)
        .output()
        .map_err(|source| {
            McpError::Provider(format!(
                "failed to run {program} {}: {source}",
                args.join(" ")
            ))
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(McpError::Provider(format!(
            "{program} {} failed: {}",
            args.join(" "),
            stderr.trim()
        )));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn compose_file(directory: &std::path::Path) -> Option<PathBuf> {
    let standalone = directory.join("compose.yml");
    if standalone.is_file() {
        return Some(standalone);
    }
    let overlay = directory.join("compose.override.yml");
    overlay.is_file().then_some(overlay)
}
