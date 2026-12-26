use std::collections::BTreeMap;
use std::fmt;

use hl_core::{BuildMode, Exposure, SourceType, VolumeMapping};
use hl_inspect::InspectedSource;
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// Secret values held only in memory and never serialized to a journal.
pub type SecretValues = BTreeMap<String, Zeroizing<String>>;

/// Wraps caller-supplied secret strings in zeroizing buffers.
#[must_use]
pub fn wrap_secrets(values: BTreeMap<String, String>) -> SecretValues {
    values
        .into_iter()
        .map(|(key, value)| (key, Zeroizing::new(value)))
        .collect()
}

/// State accumulated by the `InitNodeFlow` wizard.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct NodeInitData {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_domain: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tailscale_ip: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tunnel_id: Option<String>,
    #[serde(skip)]
    pub tunnel_credentials: Option<Zeroizing<String>>,
    #[serde(skip)]
    pub cloudflare_credentials: SecretValues,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloudflare_credentials_ciphertext: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tunnel_credentials_ciphertext: Option<String>,
    #[serde(default)]
    pub prerequisites_verified: bool,
    #[serde(default)]
    pub master_key_confirmed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restic_repository: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub access_emails: Vec<String>,
    #[serde(skip)]
    pub totp_seed: Option<Zeroizing<Vec<u8>>>,
    #[serde(skip)]
    pub admin_secrets: SecretValues,
}

impl fmt::Debug for NodeInitData {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("NodeInitData")
            .field("node_name", &self.node_name)
            .field("root_domain", &self.root_domain)
            .field("tailscale_ip", &self.tailscale_ip)
            .field("tunnel_id", &self.tunnel_id)
            .field("tunnel_credentials", &self.tunnel_credentials.is_some())
            .field(
                "cloudflare_secret_keys",
                &self.cloudflare_credentials.keys(),
            )
            .field(
                "cloudflare_credentials_encrypted",
                &self.cloudflare_credentials_ciphertext.is_some(),
            )
            .field(
                "tunnel_credentials_encrypted",
                &self.tunnel_credentials_ciphertext.is_some(),
            )
            .field("prerequisites_verified", &self.prerequisites_verified)
            .field("master_key_confirmed", &self.master_key_confirmed)
            .field("restic_repository", &self.restic_repository)
            .field("access_emails", &self.access_emails)
            .field("totp_enrolled", &self.totp_seed.is_some())
            .field("admin_secret_keys", &self.admin_secrets.keys())
            .finish()
    }
}

/// State accumulated by the `AddStackFlow` wizard.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct AddStackData {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_type: Option<SourceType>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build_mode: Option<BuildMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inspected: Option<InspectedSource>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selected_services: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published_port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exposure: Option<Exposure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subdomain: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub volumes: Vec<VolumeMapping>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_hook: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_deploy: Option<bool>,
    #[serde(skip)]
    pub secrets: SecretValues,
    #[serde(skip)]
    pub cloudflare_credentials: SecretValues,
}

impl fmt::Debug for AddStackData {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AddStackData")
            .field("stack_name", &self.stack_name)
            .field("source_type", &self.source_type)
            .field("location", &self.location)
            .field("build_mode", &self.build_mode)
            .field("selected_services", &self.selected_services)
            .field("published_port", &self.published_port)
            .field("exposure", &self.exposure)
            .field("subdomain", &self.subdomain)
            .field("volumes", &self.volumes)
            .field("backup_hook", &self.backup_hook)
            .field("branch", &self.branch)
            .field("auto_deploy", &self.auto_deploy)
            .field("secret_keys", &self.secrets.keys())
            .field(
                "cloudflare_secret_keys",
                &self.cloudflare_credentials.keys(),
            )
            .finish()
    }
}

/// Typed payload that identifies the active wizard flow.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum FlowData {
    InitNode(NodeInitData),
    AddStack(AddStackData),
}
