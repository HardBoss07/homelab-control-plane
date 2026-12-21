use std::collections::BTreeMap;
use std::fmt;

use hl_core::{BuildMode, Exposure, SourceType, VolumeMapping};
use hl_inspect::InspectedSource;
use serde::{Deserialize, Serialize};

use crate::data::FlowData;

/// Input event applied by a UI adapter at the current wizard step.
#[derive(Clone, Serialize, Deserialize)]
pub enum WizardEvent {
    HostPrerequisitesVerified {
        verified: bool,
    },
    MasterKeyConfirmed {
        confirmed: bool,
    },
    NodeIdentity {
        name: String,
    },
    RootDomain {
        domain: String,
    },
    TailscaleIp {
        ip: String,
    },
    TotpEnrollment {
        seed: Vec<u8>,
        verification_code: String,
        unix_time: u64,
    },
    AdminCredentials {
        secrets: BTreeMap<String, String>,
        restic_repository: Option<String>,
    },
    AccessEmails {
        emails: Vec<String>,
    },
    SourceSelected {
        stack_name: String,
        source_type: SourceType,
        location: String,
        build_mode: BuildMode,
    },
    ServicesSelected {
        inspected: InspectedSource,
        services: Vec<String>,
        published_port: u16,
    },
    ExposureSelected {
        exposure: Exposure,
        subdomain: String,
    },
    CloudflareCredentials {
        secrets: BTreeMap<String, String>,
        verified: bool,
    },
    TunnelConfigured {
        tunnel_id: String,
        credentials_json: zeroize::Zeroizing<String>,
    },
    SecretsProvided {
        secrets: BTreeMap<String, String>,
    },
    VolumesSelected {
        volumes: Vec<VolumeMapping>,
    },
    BackupHookSelected {
        hook: Option<String>,
    },
    DeploymentSelected {
        auto_deploy: bool,
        branch: Option<String>,
    },
    Back,
}

impl WizardEvent {
    /// Returns the event variant name for redacted debug output.
    #[must_use]
    pub const fn kind_name(&self) -> &'static str {
        match self {
            Self::HostPrerequisitesVerified { .. } => "HostPrerequisitesVerified",
            Self::MasterKeyConfirmed { .. } => "MasterKeyConfirmed",
            Self::NodeIdentity { .. } => "NodeIdentity",
            Self::RootDomain { .. } => "RootDomain",
            Self::TailscaleIp { .. } => "TailscaleIp",
            Self::TotpEnrollment { .. } => "TotpEnrollment",
            Self::AdminCredentials { .. } => "AdminCredentials",
            Self::AccessEmails { .. } => "AccessEmails",
            Self::SourceSelected { .. } => "SourceSelected",
            Self::ServicesSelected { .. } => "ServicesSelected",
            Self::ExposureSelected { .. } => "ExposureSelected",
            Self::CloudflareCredentials { .. } => "CloudflareCredentials",
            Self::TunnelConfigured { .. } => "TunnelConfigured",
            Self::SecretsProvided { .. } => "SecretsProvided",
            Self::VolumesSelected { .. } => "VolumesSelected",
            Self::BackupHookSelected { .. } => "BackupHookSelected",
            Self::DeploymentSelected { .. } => "DeploymentSelected",
            Self::Back => "Back",
        }
    }
}

impl fmt::Debug for WizardEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "WizardEvent::{}", self.kind_name())
    }
}

/// Result of applying an event to a wizard session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepOutcome {
    /// The step advanced. `None` means the flow is ready to commit.
    Advanced(Option<crate::steps::WizardStep>),
    /// Public or Zero Trust exposure requires Cloudflare credentials first.
    NeedsCloudflareCredentials,
}

impl FlowData {
    /// Returns the flow label used in journal filenames.
    #[must_use]
    pub const fn flow_label(&self) -> &'static str {
        match self {
            Self::InitNode(_) => "init-node",
            Self::AddStack(_) => "add-stack",
        }
    }
}
