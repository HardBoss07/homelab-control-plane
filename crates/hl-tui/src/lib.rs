//! Ratatui live monitor for stack health, usage, routes, deployments, and logs.

pub mod dashboard;
pub mod snapshot;
pub mod ui;

pub use dashboard::{
    ContainerUsage, DaemonView, DashboardSnapshot, DeploymentView, Focus, RouteView, StackHealth,
    StackStatus,
};
pub use snapshot::{exposure_label, load_snapshot, snapshot_from_sources};
pub use ui::render_dashboard;
