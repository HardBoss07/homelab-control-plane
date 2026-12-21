pub mod route;
pub mod stack;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::fs_atomic::sha256_hex;
use crate::layout::PathLayout;
use crate::validation::{
    validate_cgnat_ip, validate_cidr, validate_cron, validate_email, validate_hostname,
    validate_network_name, validate_path_prefix, validate_port, validate_stack_name,
    validate_volume_path,
};

use self::route::Exposure;
use self::stack::{BuildMode, SourceType, StackConfig};

/// Host node network identity and shared Docker proxy network.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeConfig {
    pub name: String,
    pub domain: String,
    pub tailscale_ip: String,
    pub proxy_network: String,
    /// CIDR of the Docker bridge pool trusted by reverse-proxied presets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy_cidr: Option<String>,
}

/// Edge ingress and DNS provider configuration referencing `vault.age` keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IngressConfig {
    pub provider: String,
    pub cf_api_token_key: String,
    pub cf_account_id_key: String,
    pub cf_zone_id_key: String,
    pub cf_tunnel_id_key: String,
    /// Subdomain that serves the admin webhook ingress. Defaults to `control`.
    #[serde(default = "default_admin_subdomain")]
    pub admin_subdomain: String,
    #[serde(default = "default_reconcile_interval")]
    pub reconcile_interval_secs: u64,
    /// Email addresses allowed through Cloudflare Access for Zero Trust routes
    /// and the admin web console.
    ///
    /// When empty, no Access policy is created and Cloudflare denies every
    /// request to the protected hostnames (fail-closed). The `/webhooks` path
    /// bypasses Access regardless.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub access_emails: Vec<String>,
}

/// Default admin subdomain when the manifest omits one.
pub const DEFAULT_ADMIN_SUBDOMAIN: &str = "control";

fn default_admin_subdomain() -> String {
    DEFAULT_ADMIN_SUBDOMAIN.to_owned()
}

impl IngressConfig {
    /// Returns the configured admin subdomain or the default.
    #[must_use]
    pub fn resolved_admin_subdomain(&self) -> &str {
        let trimmed = self.admin_subdomain.trim();
        if trimmed.is_empty() {
            DEFAULT_ADMIN_SUBDOMAIN
        } else {
            trimmed
        }
    }

    /// Returns the fully qualified admin hostname.
    #[must_use]
    pub fn admin_hostname(&self, domain: &str) -> String {
        format!("{}.{}", self.resolved_admin_subdomain(), domain.trim())
    }
}

/// Default ingress reconcile interval when the manifest omits one.
pub const DEFAULT_RECONCILE_INTERVAL_SECS: u64 = 60;

const fn default_reconcile_interval() -> u64 {
    DEFAULT_RECONCILE_INTERVAL_SECS
}

/// Global Restic backup schedule and retention settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupConfig {
    pub enabled: bool,
    pub repository_key: String,
    pub password_key: String,
    pub schedule: String,
    pub keep_daily: u32,
    pub keep_weekly: u32,
    pub keep_monthly: u32,
}

/// Root declarative manifest (`homelab.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub node: NodeConfig,
    pub ingress: IngressConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<BackupConfig>,
    #[serde(default)]
    pub stacks: BTreeMap<String, StackConfig>,
}

impl Manifest {
    /// Parses a manifest from TOML text and runs structural validation.
    pub fn from_toml_str(input: &str) -> CoreResult<Self> {
        let manifest: Self = toml::from_str(input)?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Serializes the manifest into formatted TOML text.
    pub fn to_toml_string(&self) -> CoreResult<String> {
        Ok(toml::to_string_pretty(self)?)
    }

    /// Computes a deterministic SHA-256 fingerprint of the serialized manifest.
    pub fn fingerprint(&self) -> CoreResult<String> {
        let serialized = self.to_toml_string()?;
        Ok(sha256_hex(serialized.as_bytes()))
    }

    /// Validates invariants across node settings, stacks, and routes.
    pub fn validate(&self) -> CoreResult<()> {
        if self.node.name.trim().is_empty() {
            return Err(CoreError::Validation("node.name cannot be empty".into()));
        }
        if self.node.domain.trim().is_empty() {
            return Err(CoreError::Validation("node.domain cannot be empty".into()));
        }
        validate_hostname(&self.node.domain)?;
        validate_cgnat_ip(&self.node.tailscale_ip)?;
        validate_network_name(&self.node.proxy_network)?;
        if let Some(cidr) = &self.node.proxy_cidr {
            validate_cidr(cidr)?;
        }
        for email in &self.ingress.access_emails {
            validate_email(email)?;
        }
        if self.ingress.reconcile_interval_secs == 0 {
            return Err(CoreError::Validation(
                "ingress.reconcile_interval_secs must be greater than zero".into(),
            ));
        }
        if let Some(backup) = &self.backup {
            validate_cron(&backup.schedule)?;
        }

        for (name, stack) in &self.stacks {
            validate_stack(name, stack)?;
        }

        Ok(())
    }
}

/// Returns true when a stack name passes `validate_stack_name`.
#[must_use]
pub fn is_valid_stack_name(name: &str) -> bool {
    validate_stack_name(name).is_ok()
}

fn validate_stack(name: &str, stack: &StackConfig) -> CoreResult<()> {
    validate_stack_name(name)?;
    if let Some(schedule) = &stack.update.schedule {
        validate_cron(schedule)?;
    }
    let mut service_ids: std::collections::BTreeMap<&str, (Option<u32>, Option<u32>)> =
        std::collections::BTreeMap::new();
    for volume in &stack.volumes {
        validate_volume_path(&volume.host_subpath)?;
        validate_volume_path(&volume.container_path)?;
        if volume.gid.is_some() && volume.uid.is_none() {
            return Err(CoreError::Validation(format!(
                "stack '{name}' volume '{}' sets gid without uid",
                volume.host_subpath
            )));
        }
        let entry = service_ids
            .entry(volume.container_service.as_str())
            .or_insert((volume.uid, volume.gid));
        if *entry != (volume.uid, volume.gid) {
            return Err(CoreError::Validation(format!(
                "stack '{name}' service '{}' has conflicting uid/gid values across volumes",
                volume.container_service
            )));
        }
    }

    if stack.source_type == SourceType::Git && stack.repo.as_deref().unwrap_or("").is_empty() {
        return Err(CoreError::Validation(format!(
            "stack '{name}' has source_type 'git' without a repository URL"
        )));
    }

    if matches!(stack.build_mode, BuildMode::Image)
        && stack.image.as_deref().unwrap_or("").is_empty()
    {
        return Err(CoreError::Validation(format!(
            "stack '{name}' has build_mode 'image' without an image reference"
        )));
    }

    for route in &stack.routes {
        if route.exposure != Exposure::Internal && route.subdomain.trim().is_empty() {
            return Err(CoreError::Validation(format!(
                "stack '{name}' has a non-internal route with an empty subdomain"
            )));
        }
        if !route.subdomain.trim().is_empty() {
            validate_hostname(&route.subdomain)?;
        }
        if let Some(prefix) = &route.path_prefix {
            validate_path_prefix(prefix)?;
        }
        if route.port == 0 {
            return Err(CoreError::Validation(format!(
                "stack '{name}' route '{}' has invalid port 0",
                route.service
            )));
        }
        validate_port(route.port)?;
    }

    Ok(())
}

/// Reads and parses the manifest from the standard layout path.
pub fn load_manifest(layout: &PathLayout) -> CoreResult<Manifest> {
    let path = layout.manifest_path();
    let text = std::fs::read_to_string(&path).map_err(|source| CoreError::Io { path, source })?;
    Manifest::from_toml_str(&text)
}
