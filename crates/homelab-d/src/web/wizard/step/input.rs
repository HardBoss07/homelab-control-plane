//! Typed wire schema for wizard step submissions.

use std::collections::BTreeMap;

use hl_core::{BuildMode, Exposure, SourceType, VolumeMapping};
use serde::Deserialize;

/// Body shared by `POST /api/wizard/init/step` and `/api/wizard/add/step`.
#[derive(Debug, Deserialize)]
pub struct StepRequest {
    pub session_id: String,
    #[serde(flatten)]
    pub input: StepInput,
}

/// How the operator supplies the Cloudflare Tunnel during TunnelSetup,
/// mirroring the `hl-cli` choices: server-side create, reuse of an
/// existing tunnel, or manual (bring your own) credentials.
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TunnelMode {
    #[default]
    Manual,
    Create,
    Reuse,
}

/// One validated wizard step payload, tagged by the `step` field.
#[derive(Debug, Deserialize)]
#[serde(tag = "step", rename_all = "kebab-case")]
pub enum StepInput {
    HostPrerequisites {
        #[serde(default)]
        verified: bool,
    },
    MasterKeyBackup {
        #[serde(default)]
        secret_saved: bool,
        #[serde(default)]
        recipient_saved: bool,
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
        code: String,
    },
    AdminCredentials {
        #[serde(default)]
        restic_repository: Option<String>,
        #[serde(default)]
        restic_password: Option<String>,
        #[serde(default)]
        web_api_token_saved: bool,
        #[serde(default)]
        webhook_secret_saved: bool,
    },
    AccessEmails {
        #[serde(default)]
        emails: String,
        #[serde(default)]
        confirm_empty: bool,
    },
    SourceSelected {
        stack_name: String,
        source_type: SourceType,
        location: String,
        build_mode: BuildMode,
    },
    ServicesSelected {
        #[serde(default)]
        services: Vec<String>,
        published_port: u16,
    },
    ExposureSelected {
        exposure: Exposure,
        #[serde(default)]
        subdomain: String,
    },
    CloudflareCredentials {
        #[serde(default)]
        secrets: BTreeMap<String, String>,
    },
    TunnelSetup {
        #[serde(default)]
        mode: TunnelMode,
        #[serde(default)]
        tunnel_name: String,
        #[serde(default)]
        tunnel_id: String,
        #[serde(default)]
        credentials_json: String,
    },
    SecretsProvided {
        #[serde(default)]
        secrets: BTreeMap<String, String>,
    },
    VolumesSelected {
        #[serde(default)]
        volumes: Vec<VolumeMapping>,
    },
    BackupHookSelected {
        #[serde(default)]
        hook: Option<String>,
    },
    DeploymentSelected {
        #[serde(default)]
        auto_deploy: bool,
        #[serde(default)]
        branch: Option<String>,
    },
    Back,
}
