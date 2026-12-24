use serde::{Deserialize, Serialize};

/// Ordered wizard step identifiers shared by both flows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum WizardStep {
    // InitNodeFlow
    HostPrerequisites,
    MasterKeyBackup,
    NodeIdentity,
    RootDomain,
    TailscaleIp,
    CloudflareSetup,
    TunnelSetup,
    TotpEnrollment,
    AdminCredentials,
    AccessEmails,
    // AddStackFlow
    SourceSelection,
    ServiceSelection,
    ExposureTier,
    ScopedSecrets,
    VolumeMapping,
    BackupHook,
    DeploymentOptions,
}

impl WizardStep {
    /// Returns a concise human-readable label for terminal prompts.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::HostPrerequisites => "Host prerequisites",
            Self::MasterKeyBackup => "Master key backup",
            Self::NodeIdentity => "Node identity",
            Self::RootDomain => "Root domain",
            Self::TailscaleIp => "Tailscale IP",
            Self::CloudflareSetup => "Cloudflare credentials",
            Self::TunnelSetup => "Tunnel setup",
            Self::TotpEnrollment => "TOTP enrollment",
            Self::AdminCredentials => "Admin credentials",
            Self::AccessEmails => "Admin access emails",
            Self::SourceSelection => "Source selection",
            Self::ServiceSelection => "Service and port selection",
            Self::ExposureTier => "Exposure tier",
            Self::ScopedSecrets => "Scoped secrets",
            Self::VolumeMapping => "Volume mapping",
            Self::BackupHook => "Database dump pre-hook",
            Self::DeploymentOptions => "Deployment options",
        }
    }
}

/// Steps executed by `hl-cli init`.
pub const INIT_NODE_STEPS: [WizardStep; 10] = [
    WizardStep::HostPrerequisites,
    WizardStep::MasterKeyBackup,
    WizardStep::NodeIdentity,
    WizardStep::RootDomain,
    WizardStep::TailscaleIp,
    WizardStep::CloudflareSetup,
    WizardStep::TunnelSetup,
    WizardStep::TotpEnrollment,
    WizardStep::AdminCredentials,
    WizardStep::AccessEmails,
];

/// Steps executed by `hl-cli add`.
pub const ADD_STACK_STEPS: [WizardStep; 7] = [
    WizardStep::SourceSelection,
    WizardStep::ServiceSelection,
    WizardStep::ExposureTier,
    WizardStep::ScopedSecrets,
    WizardStep::VolumeMapping,
    WizardStep::BackupHook,
    WizardStep::DeploymentOptions,
];
