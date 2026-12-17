//! Ratatui live monitor for stack health, usage, routes, deployments, and logs.

pub mod dashboard;
pub mod error;
pub mod snapshot;
pub mod ui;

pub use dashboard::{
    ContainerMetrics, ContainerUsage, DaemonView, DashboardSnapshot, DeploymentView, Focus,
    RouteView, StackHealth, StackStatus,
};
pub use error::TuiError;
pub use snapshot::{exposure_label, load_snapshot, snapshot_from_sources};
pub use ui::render_dashboard;
