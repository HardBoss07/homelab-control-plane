//! Typed wipe plan model and the fixed host paths a wipe understands.

use std::path::{Path, PathBuf};

use hl_core::{CORE_INGRESS_CLOUDFLARED_SERVICE, CORE_INGRESS_TRAEFIK_SERVICE};

/// systemd unit managed by the control plane.
pub const UNIT_NAME: &str = "homelab-d.service";
/// Installed unit path outside the control plane root.
pub const INSTALLED_UNIT: &str = "/etc/systemd/system/homelab-d.service";
/// Control-plane systemd drop-in directory.
pub const UNIT_DROPIN_DIR: &str = "/etc/systemd/system/homelab-d.service.d";
/// Sealed age identity managed by systemd credentials.
pub const SEALED_CREDENTIAL: &str = "/etc/credstore.encrypted/homelab-age.cred";
/// RAM-backed daemon state directory.
pub const RUNTIME_STATE_DIR: &str = "/run/homelab-d";
/// Confirmation phrase used when no manifest names the node.
pub const DEFAULT_CONFIRMATION_PHRASE: &str = "WIPE homelab-control-plane";
/// Container names owned by the core ingress stack.
pub const CONTROL_PLANE_CONTAINERS: &[&str] = &[
    CORE_INGRESS_TRAEFIK_SERVICE,
    CORE_INGRESS_CLOUDFLARED_SERVICE,
];
/// Binaries installed by `scripts/install.sh` and preserved by a wipe.
pub const PRESERVED_BINARIES: &[&str] = &[
    "homelab-d",
    "hl-cli",
    "hl-tui",
    "hl-log",
    "hl-mcp",
    "hl-verify-live",
    "hl-verify-live-report.py",
];
/// Root-level state directories removed by a wipe. `deploy/` is preserved.
pub const STATE_SUBDIRS: &[&str] = &[
    "config", "secrets", "runtime", "sources", "data", "logs", "staging", "backups",
];

/// Operator-supplied wipe options.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WipeOptions {
    /// Inspect and print the plan without mutating the host.
    pub dry_run: bool,
    /// Pass `-v` to `docker compose down` for tracked projects.
    pub include_volumes: bool,
    /// Delete the Cloudflare Tunnel, managed DNS CNAMEs, and `homelab-`
    /// Access applications using the vault credentials before deleting them.
    pub delete_cloudflare: bool,
    /// Exact confirmation phrase for non-interactive runs.
    pub confirm: Option<String>,
    /// Final acknowledgment that there is no undo.
    pub acknowledged: bool,
}

/// Category of an item that survives the wipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreservedKind {
    /// Installed executable under `/usr/local/bin`.
    Binary,
    /// System user or group.
    UserGroup,
    /// Deployment files read by `hl-cli init`.
    DeployDir,
}

/// One item that a wipe keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreservedItem {
    /// Category of the item.
    pub kind: PreservedKind,
    /// Human-readable label.
    pub label: String,
    /// Host path when the item is a file or directory.
    pub path: Option<PathBuf>,
}

/// Ordered systemd action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SystemdAction {
    /// Stop `homelab-d`.
    StopDaemon,
    /// Disable `homelab-d` at boot.
    DisableDaemon,
    /// Delete the installed unit file.
    RemoveUnit(PathBuf),
    /// Delete the control-plane drop-in directory.
    RemoveDropIns(PathBuf),
    /// Reload the systemd manager configuration.
    DaemonReload,
}

impl SystemdAction {
    /// Returns the filesystem path touched by the action, when any.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::RemoveUnit(path) | Self::RemoveDropIns(path) => Some(path),
            Self::StopDaemon | Self::DisableDaemon | Self::DaemonReload => None,
        }
    }

    /// Returns a short printable description.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::StopDaemon => format!("systemctl stop {UNIT_NAME}"),
            Self::DisableDaemon => format!("systemctl disable {UNIT_NAME}"),
            Self::RemoveUnit(path) => format!("remove unit {}", path.display()),
            Self::RemoveDropIns(path) => format!("remove drop-ins {}", path.display()),
            Self::DaemonReload => "systemctl daemon-reload".to_owned(),
        }
    }
}

/// Why a Compose project is considered part of the control plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StackOrigin {
    /// Tracked in `homelab.toml`.
    Manifest,
    /// The Traefik and cloudflared stack.
    CoreIngress,
    /// Discovered from Docker Compose labels under the control plane root.
    Labeled,
}

/// A Compose project that a wipe stops and removes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DockerStack {
    /// Compose project name.
    pub project: String,
    /// Discovery origin.
    pub origin: StackOrigin,
    /// Rendered Compose files, when they still exist.
    pub files: Vec<PathBuf>,
    /// Container names reported by Docker for the project.
    pub containers: Vec<String>,
    /// Working directory for the Compose invocation.
    pub workdir: PathBuf,
}

/// A Compose project reported by the Docker probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManagedProject {
    /// Compose project name.
    pub project: String,
    /// Compose config files reported by Docker.
    pub files: Vec<PathBuf>,
}

/// Planned handling of the shared proxy network.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkPlan {
    /// Network name.
    pub name: String,
    /// Non-control-plane containers attached at plan time.
    pub attachments: Vec<String>,
    /// True when the network is removed.
    pub remove: bool,
    /// Human-readable explanation.
    pub reason: String,
}

/// Complete, inspectable wipe plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WipePlan {
    /// Control plane root.
    pub root: PathBuf,
    /// Exact phrase the operator must type.
    pub confirmation_phrase: String,
    /// Items kept by the wipe.
    pub preserved_items: Vec<PreservedItem>,
    /// Ordered systemd actions.
    pub systemd_actions: Vec<SystemdAction>,
    /// Sealed credential files to delete.
    pub credential_files: Vec<PathBuf>,
    /// Tracked Compose projects to tear down.
    pub docker_stacks: Vec<DockerStack>,
    /// Directories to delete, in order.
    pub paths_to_delete: Vec<PathBuf>,
    /// Shared proxy network handling.
    pub network: NetworkPlan,
    /// Resources outside the host that the wipe does not touch.
    pub external_warnings: Vec<String>,
    /// True when `docker compose down -v` is planned.
    pub include_volumes: bool,
}

impl WipePlan {
    /// Returns true when the plan has no filesystem deletions.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.paths_to_delete.is_empty() && self.credential_files.is_empty()
    }
}
