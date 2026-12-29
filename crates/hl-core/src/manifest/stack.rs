use serde::{Deserialize, Serialize};

use super::route::RouteConfig;

/// Origin type for a managed stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SourceType {
    Git,
    Preset,
    Image,
}

/// Image build and delivery strategy for a stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BuildMode {
    Ghcr,
    Local,
    Image,
}

/// Host data volume mapping under `/srv/homelab/data/<stack>/<host_subpath>`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VolumeMapping {
    pub container_service: String,
    pub container_path: String,
    pub host_subpath: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gid: Option<u32>,
}

/// Optional database dump hook executed prior to Restic backup snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackBackupConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_hook: Option<String>,
}

/// Image update strategy for a stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateMode {
    /// Only update when an operator asks.
    #[default]
    Manual,
    /// Pull a new digest for the configured tag and roll back on failure.
    PinnedDigest,
    /// Track a floating tag without digest pinning.
    Floating,
}

/// Default health check window after an image update.
pub const DEFAULT_HEALTH_TIMEOUT_SECS: u64 = 60;

const fn default_health_timeout() -> u64 {
    DEFAULT_HEALTH_TIMEOUT_SECS
}

/// Declarative image update policy for a stack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdatePolicy {
    #[serde(default)]
    pub mode: UpdateMode,
    /// Cron expression for scheduled update checks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedule: Option<String>,
    #[serde(default)]
    pub pre_update_backup: bool,
    #[serde(default = "default_health_timeout")]
    pub health_timeout_secs: u64,
}

impl Default for UpdatePolicy {
    fn default() -> Self {
        Self {
            mode: UpdateMode::Manual,
            schedule: None,
            pre_update_backup: false,
            health_timeout_secs: DEFAULT_HEALTH_TIMEOUT_SECS,
        }
    }
}

/// Declarative specification for an application stack.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StackConfig {
    pub source_type: SourceType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    pub build_mode: BuildMode,
    #[serde(default)]
    pub auto_deploy: bool,
    /// Opts a public or Zero Trust stack into the Cloudflare Under Attack exemption.
    #[serde(default, skip_serializing_if = "is_false")]
    pub bypass_under_attack: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volumes: Vec<VolumeMapping>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub routes: Vec<RouteConfig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<StackBackupConfig>,
    #[serde(default)]
    pub update: UpdatePolicy,
}

fn is_false(value: &bool) -> bool {
    !*value
}
