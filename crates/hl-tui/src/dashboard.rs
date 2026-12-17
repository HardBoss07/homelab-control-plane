//! Deterministic dashboard model rendered by the Ratatui interface.

use hl_ipc::OsUpdateStatus;
use hl_log::LogEntry;

/// Point-in-time health and resource metrics for one container.
///
/// Mirrors `hl_docker::ContainerMetrics` so the dashboard avoids depending on `hl-docker`.
#[derive(Debug, Clone, PartialEq)]
pub struct ContainerMetrics {
    pub name: String,
    pub status: String,
    pub health: Option<String>,
    pub cpu_percent: f64,
    pub memory_bytes: u64,
}

/// Aggregated health for one managed stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackStatus {
    Running,
    Stopped,
    Degraded,
}

impl StackStatus {
    /// Returns the uppercase status label used by the dashboard.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Running => "RUNNING",
            Self::Stopped => "STOPPED",
            Self::Degraded => "DEGRADED",
        }
    }
}

/// Point-in-time usage for one container.
#[derive(Debug, Clone, PartialEq)]
pub struct ContainerUsage {
    pub name: String,
    pub cpu_percent: f64,
    pub memory_bytes: u64,
}

impl From<&ContainerMetrics> for ContainerUsage {
    fn from(metrics: &ContainerMetrics) -> Self {
        Self {
            name: metrics.name.clone(),
            cpu_percent: metrics.cpu_percent,
            memory_bytes: metrics.memory_bytes,
        }
    }
}

/// Health and resource usage for one stack.
#[derive(Debug, Clone, PartialEq)]
pub struct StackHealth {
    pub name: String,
    pub status: StackStatus,
    pub containers: Vec<ContainerUsage>,
}

impl StackHealth {
    /// Builds a stack health row from live Docker container metrics.
    #[must_use]
    pub fn from_metrics(name: &str, metrics: &[ContainerMetrics]) -> Self {
        let running = metrics
            .iter()
            .filter(|metric| metric.status.eq_ignore_ascii_case("running"))
            .count();
        let degraded = metrics.iter().any(|metric| {
            metric
                .health
                .as_deref()
                .is_some_and(|health| health.eq_ignore_ascii_case("unhealthy"))
        });
        let status = if metrics.is_empty() || running == 0 {
            StackStatus::Stopped
        } else if running < metrics.len() || degraded {
            StackStatus::Degraded
        } else {
            StackStatus::Running
        };
        Self {
            name: name.to_owned(),
            status,
            containers: metrics.iter().map(ContainerUsage::from).collect(),
        }
    }
}

/// One compiled route displayed in the ingress section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouteView {
    pub domain: String,
    pub service: String,
    pub exposure: String,
    pub path_prefix: Option<String>,
}

/// One recent deployment record from `runtime/state.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeploymentView {
    pub stack: String,
    pub image: String,
    pub digest: String,
    pub timestamp: u64,
}

/// Daemon timestamps and host OS update state shown in the health header.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DaemonView {
    pub last_reconcile: Option<u64>,
    pub last_backup: Option<u64>,
    pub last_verify: Option<u64>,
    pub verified_snapshots: Option<usize>,
    pub os_updates: OsUpdateStatus,
}

/// Keyboard focus target for the scrollable panes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Health,
    Stats,
    Routes,
    Deployments,
    Logs,
}

impl Focus {
    /// Advances focus to the next pane in display order.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Health => Self::Stats,
            Self::Stats => Self::Routes,
            Self::Routes => Self::Deployments,
            Self::Deployments => Self::Logs,
            Self::Logs => Self::Health,
        }
    }
}

/// Complete renderable state of the live monitor.
#[derive(Debug, Clone, PartialEq)]
pub struct DashboardSnapshot {
    pub daemon: DaemonView,
    pub stacks: Vec<StackHealth>,
    pub routes: Vec<RouteView>,
    pub deployments: Vec<DeploymentView>,
    pub logs: Vec<LogEntry>,
    pub focus: Focus,
    pub(crate) log_scroll: usize,
}

impl DashboardSnapshot {
    /// Creates an empty snapshot with focus on stack health.
    #[must_use]
    pub fn new() -> Self {
        Self {
            daemon: DaemonView::default(),
            stacks: Vec::new(),
            routes: Vec::new(),
            deployments: Vec::new(),
            logs: Vec::new(),
            focus: Focus::Health,
            log_scroll: 0,
        }
    }

    /// Returns the current first visible log index.
    #[must_use]
    pub fn log_scroll(&self) -> usize {
        self.log_scroll
    }

    /// Moves the log viewport down by one line.
    pub fn scroll_logs_down(&mut self) {
        let maximum = self.logs.len().saturating_sub(1);
        if self.log_scroll < maximum {
            self.log_scroll += 1;
        }
    }

    /// Moves the log viewport up by one line.
    pub fn scroll_logs_up(&mut self) {
        self.log_scroll = self.log_scroll.saturating_sub(1);
    }

    /// Returns the visible log slice for a pane of `height` lines.
    #[must_use]
    pub fn visible_logs(&self, height: usize) -> &[LogEntry] {
        if height == 0 || self.log_scroll >= self.logs.len() {
            return &[];
        }
        let end = (self.log_scroll + height).min(self.logs.len());
        &self.logs[self.log_scroll..end]
    }

    /// Advances the focused pane.
    pub fn focus_next(&mut self) {
        self.focus = self.focus.next();
    }
}

impl Default for DashboardSnapshot {
    fn default() -> Self {
        Self::new()
    }
}
