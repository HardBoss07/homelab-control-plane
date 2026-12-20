//! Injectable data sources and action sinks used by the MCP server.

use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

use hl_core::PathLayout;
use hl_core::rolling_tail::{ROLLING_TAIL_LIMIT_BYTES, read_bounded_tail};
use serde::Serialize;

use crate::error::{McpError, McpResult};

mod docker;
mod ipc;
pub use docker::{ComposeLogProvider, DockerStatsProvider, parse_cpu_percent, parse_memory_bytes};
pub use ipc::IpcActionExecutor;

#[derive(Debug)]
struct CountingReader<R> {
    inner: R,
    bytes_read: u64,
}

impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let read = self.inner.read(buf)?;
        self.bytes_read += read as u64;
        Ok(read)
    }
}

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
        // O_NOFOLLOW refuses a planted symlink; a missing log stays empty.
        // The read keeps only the rolling tail so a huge log never loads into
        // memory (docs/OPERATIONS.md section 6.1).
        let opened = hl_core::open_no_follow(&path).and_then(|mut file| {
            let len = file.metadata()?.len();
            let start = len.saturating_sub(ROLLING_TAIL_LIMIT_BYTES as u64);
            if start > 0 {
                file.seek(SeekFrom::Start(start))?;
            }
            let mut reader = CountingReader {
                inner: &mut file,
                bytes_read: 0,
            };
            let tail = read_bounded_tail(&mut reader, ROLLING_TAIL_LIMIT_BYTES)?;
            let truncated = start > 0 || reader.bytes_read > ROLLING_TAIL_LIMIT_BYTES as u64;
            Ok((truncated, tail))
        });
        let (truncated, bytes) = match opened {
            Ok(read) => read,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(source) => return Err(McpError::Io { path, source }),
        };
        let decoded = String::from_utf8_lossy(&bytes);
        let text: &str = if truncated {
            // The cap cut the oldest line in half: drop the partial fragment
            // through its newline so callers never get a broken half-line.
            match decoded.find('\n') {
                Some(index) => &decoded[index + 1..],
                None => "",
            }
        } else {
            &decoded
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
