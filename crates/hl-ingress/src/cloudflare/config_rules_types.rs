//! Types for Cloudflare zone configuration rules used by Under Attack bypasses.

use serde::{Deserialize, Serialize};

/// Stable rule reference owned by this control plane.
pub const UAM_BYPASS_RULE_REF: &str = "homelab_control_plane_uam_bypass";
/// Cloudflare ruleset phase for zone configuration rules.
pub const CONFIG_SETTINGS_PHASE: &str = "http_config_settings";

/// Outcome of ensuring the Under Attack Configuration Rule exemption.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleOutcome {
    /// The zone is not in Under Attack mode; no rule was changed.
    NotUnderAttack,
    /// A new ruleset or managed rule was created.
    Created,
    /// The existing managed rule was updated.
    Updated,
    /// The existing managed rule already matched the desired state.
    Unchanged,
    /// The API token lacks Zone Settings or Config Rules permissions.
    MissingPermissions,
}

/// Security level action parameters for a configuration rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecurityLevelParameters {
    pub security_level: String,
}

/// Managed configuration rule payload sent to the Cloudflare API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfigurationRule {
    #[serde(rename = "ref")]
    pub reference: String,
    pub description: String,
    pub expression: String,
    pub action: String,
    pub action_parameters: SecurityLevelParameters,
    pub enabled: bool,
}
