//! Compact step summaries and confirmations for `hl-cli add`.

use std::collections::BTreeMap;

use anyhow::Result;
use hl_core::terminal_config::{BADGE_WARN, Role, paint, stdout_color_enabled};
use hl_core::{BuildMode, Exposure, SourceType};
use hl_wizard::{AddStackData, WizardStep};

use crate::prompts::Prompt;

/// How a collected secret value entered the vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretStatus {
    Generated,
    Entered,
    Visible,
}

/// Per-session secret provenance and weak-password warnings for summaries.
#[derive(Debug, Default, Clone)]
pub struct AddSummary {
    statuses: BTreeMap<String, SecretStatus>,
    weak: Vec<String>,
}

impl AddSummary {
    /// Clears prior secret provenance when the secrets step restarts.
    pub fn clear_secrets(&mut self) {
        self.statuses.clear();
        self.weak.clear();
    }

    /// Records how one secret key was collected.
    pub fn record_secret(&mut self, key: &str, status: SecretStatus) {
        self.statuses.insert(key.to_owned(), status);
    }

    /// Marks a manually entered key as weak for the summary warning.
    pub fn record_weak(&mut self, key: &str) {
        if !self.weak.iter().any(|item| item == key) {
            self.weak.push(key.to_owned());
        }
    }

    fn status(&self, key: &str) -> SecretStatus {
        self.statuses
            .get(key)
            .copied()
            .unwrap_or(SecretStatus::Entered)
    }

    fn is_weak(&self, key: &str) -> bool {
        self.weak.iter().any(|item| item == key)
    }
}

/// Prints the summary for the completed major step and asks for confirmation.
pub fn confirm_group(
    step: WizardStep,
    data: &AddStackData,
    summary: &AddSummary,
    prompt: &mut dyn Prompt,
) -> Result<bool> {
    let Some(title) = group_title(step) else {
        return Ok(true);
    };
    prompt.message(&format!("Step summary: {title}"))?;
    for line in summary_lines(step, data, summary) {
        prompt.message(&line)?;
    }
    prompt.confirm_default("Continue with these settings?", true)
}

fn group_title(step: WizardStep) -> Option<&'static str> {
    match step {
        WizardStep::ServiceSelection => Some("basics and source"),
        WizardStep::ExposureTier => Some("exposure and ingress"),
        WizardStep::ScopedSecrets => Some("secrets"),
        WizardStep::BackupHook => Some("volumes and backup hook"),
        WizardStep::DeploymentOptions => Some("final review"),
        _ => None,
    }
}

fn summary_lines(step: WizardStep, data: &AddStackData, summary: &AddSummary) -> Vec<String> {
    match step {
        WizardStep::ServiceSelection => source_lines(data),
        WizardStep::ExposureTier => exposure_lines(data),
        WizardStep::ScopedSecrets => secret_lines(data, summary),
        WizardStep::BackupHook => volume_lines(data)
            .into_iter()
            .chain(std::iter::once(backup_line(data)))
            .collect(),
        WizardStep::DeploymentOptions => {
            let mut lines = source_lines(data);
            lines.extend(exposure_lines(data));
            lines.extend(volume_lines(data));
            lines.push(backup_line(data));
            lines.extend(deployment_lines(data));
            lines.extend(secret_lines(data, summary));
            lines
        }
        _ => Vec::new(),
    }
}

fn source_lines(data: &AddStackData) -> Vec<String> {
    let stack = data.stack_name.as_deref().unwrap_or("(unset)");
    let source = match data.source_type {
        Some(SourceType::Git) => "git",
        Some(SourceType::Preset) => "preset",
        Some(SourceType::Image) => "image",
        None => "unset",
    };
    let location = data.location.as_deref().unwrap_or("(unset)");
    let build = match data.build_mode {
        Some(BuildMode::Ghcr) => "ghcr",
        Some(BuildMode::Local) => "local",
        Some(BuildMode::Image) => "image",
        None => "unset",
    };
    let services = if data.selected_services.is_empty() {
        "(none)".to_owned()
    } else {
        data.selected_services.join(", ")
    };
    let port = data
        .published_port
        .map_or_else(|| "unset".to_owned(), |port| port.to_string());
    vec![
        format!("  stack: {stack}"),
        format!("  source: {source} ({location}), build {build}"),
        format!("  services: {services}, port {port}"),
    ]
}

fn exposure_lines(data: &AddStackData) -> Vec<String> {
    let exposure = match data.exposure {
        Some(Exposure::Public) => "public",
        Some(Exposure::ZeroTrust) => "zero-trust",
        Some(Exposure::Tailscale) => "tailscale",
        Some(Exposure::Internal) => "internal",
        None => "unset",
    };
    let subdomain = data
        .subdomain
        .as_deref()
        .filter(|value| !value.is_empty())
        .unwrap_or("(none)");
    vec![
        format!("  exposure: {exposure}"),
        format!("  subdomain: {subdomain}"),
    ]
}

fn volume_lines(data: &AddStackData) -> Vec<String> {
    if data.volumes.is_empty() {
        return vec!["  volumes: (none)".to_owned()];
    }
    data.volumes
        .iter()
        .map(|volume| {
            let ownership = match (volume.uid, volume.gid) {
                (Some(uid), Some(gid)) => format!(" uid={uid} gid={gid}"),
                (Some(uid), None) => format!(" uid={uid}"),
                (None, Some(gid)) => format!(" gid={gid}"),
                (None, None) => String::new(),
            };
            format!(
                "  volume: {}:{} -> data/{}{ownership}",
                volume.container_service, volume.container_path, volume.host_subpath
            )
        })
        .collect()
}

fn backup_line(data: &AddStackData) -> String {
    format!(
        "  backup hook: {}",
        data.backup_hook.as_deref().unwrap_or("(none)")
    )
}

fn deployment_lines(data: &AddStackData) -> Vec<String> {
    let branch = data.branch.as_deref().unwrap_or("(none)");
    let auto_deploy = data.auto_deploy.unwrap_or(false);
    vec![
        format!("  branch: {branch}"),
        format!("  auto deploy: {auto_deploy}"),
    ]
}

fn secret_lines(data: &AddStackData, summary: &AddSummary) -> Vec<String> {
    if data.secrets.is_empty() {
        return vec!["  secrets: (none)".to_owned()];
    }
    data.secrets
        .iter()
        .map(|(key, value)| match summary.status(key) {
            SecretStatus::Visible => format!("  {key}: {}", value.as_str()),
            SecretStatus::Generated => {
                format!("  {key}: [generated, stored encrypted]")
            }
            SecretStatus::Entered if summary.is_weak(key) => {
                let badge = paint(Role::Warn, BADGE_WARN, stdout_color_enabled(false));
                format!("  {key}: [entered, stored encrypted] {badge} weak value")
            }
            SecretStatus::Entered => format!("  {key}: [entered, stored encrypted]"),
        })
        .collect()
}
