//! Optional QUIC receive-buffer tuning offered during `hl-cli init`.
//!
//! cloudflared's QUIC transport needs a larger `net.core.rmem_max` than many
//! Linux defaults provide. The doctor check reports it as a warning; init
//! offers the same fix and persists it as a sysctl drop-in when running as
//! root.

use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result};
use hl_core::{QUIC_UDP_RMEM_MAX_KIB, atomic_write_unmanaged};

use crate::host_checks::is_root;
use crate::prompts::Prompt;

/// Procfs path of the UDP receive buffer ceiling.
pub const RMEM_MAX_PATH: &str = "/proc/sys/net/core/rmem_max";
/// Sysctl key tuned for cloudflared QUIC.
pub const RMEM_SYSCTL_KEY: &str = "net.core.rmem_max";
/// Byte ceiling QUIC needs, derived from the shared doctor constant.
pub const RMEM_TARGET_BYTES: u64 = QUIC_UDP_RMEM_MAX_KIB * 1024;
/// Drop-in installed by init when the operator accepts the tuning.
pub const RMEM_DROPIN_PATH: &str = "/etc/sysctl.d/99-homelab-quic.conf";

/// Parses the numeric value reported by procfs or sysctl.
#[must_use]
pub fn parse_rmem_max(text: &str) -> Option<u64> {
    text.trim().parse::<u64>().ok()
}

/// Returns true when a known current value is below the QUIC threshold.
#[must_use]
pub fn below_threshold(current: u64) -> bool {
    current < RMEM_TARGET_BYTES
}

/// Renders the persisted sysctl drop-in file.
#[must_use]
pub fn dropin_content() -> String {
    format!("{RMEM_SYSCTL_KEY} = {RMEM_TARGET_BYTES}\n")
}

/// Returns the manual commands for a non-root or declined apply path.
#[must_use]
pub fn manual_commands() -> Vec<String> {
    vec![
        format!("sudo sysctl -w {RMEM_SYSCTL_KEY}={RMEM_TARGET_BYTES}"),
        format!(
            "printf '%s\\n' '{key} = {value}' | sudo tee {path}",
            key = RMEM_SYSCTL_KEY,
            value = RMEM_TARGET_BYTES,
            path = RMEM_DROPIN_PATH
        ),
        format!("sudo sysctl -p {RMEM_DROPIN_PATH}"),
    ]
}

/// Offers to raise and persist `net.core.rmem_max` when it is below target.
pub fn offer_rmem_max(prompt: &mut dyn Prompt) -> Result<()> {
    let current = match fs::read_to_string(RMEM_MAX_PATH) {
        Ok(text) => parse_rmem_max(&text),
        Err(_) => None,
    };
    let Some(current) = current else {
        prompt.message(&format!(
            "Could not read {RMEM_MAX_PATH}; verify {RMEM_SYSCTL_KEY} is at least \
             {RMEM_TARGET_BYTES} bytes with `sysctl {RMEM_SYSCTL_KEY}`."
        ))?;
        return Ok(());
    };
    if !below_threshold(current) {
        return Ok(());
    }
    prompt.message(&format!(
        "{RMEM_SYSCTL_KEY} is {current} bytes; cloudflared QUIC needs at least \
         {RMEM_TARGET_BYTES} bytes."
    ))?;
    if is_root() {
        let apply = prompt.confirm_default(
            &format!(
                "Raise {RMEM_SYSCTL_KEY} to {RMEM_TARGET_BYTES} now and persist it in \
                 {RMEM_DROPIN_PATH}?"
            ),
            true,
        )?;
        if apply {
            match apply_as_root() {
                Ok(()) => {
                    prompt.message(&format!(
                        "Applied {RMEM_SYSCTL_KEY}={RMEM_TARGET_BYTES} and wrote \
                         {RMEM_DROPIN_PATH}."
                    ))?;
                    return Ok(());
                }
                Err(error) => {
                    prompt.message(&format!(
                        "Could not apply {RMEM_SYSCTL_KEY}: {error}. Apply it manually:"
                    ))?;
                }
            }
        }
    } else {
        prompt.message(&format!(
            "Run these commands with sudo to raise {RMEM_SYSCTL_KEY} and persist it:"
        ))?;
    }
    for command in manual_commands() {
        prompt.message(&format!("  {command}"))?;
    }
    Ok(())
}

fn apply_as_root() -> Result<()> {
    let spec = format!("{RMEM_SYSCTL_KEY}={RMEM_TARGET_BYTES}");
    let status = Command::new("sysctl")
        .args(["-w", &spec])
        .status()
        .context("failed to run sysctl")?;
    if !status.success() {
        anyhow::bail!("sysctl -w {spec} exited with {status}");
    }
    let dropin = Path::new(RMEM_DROPIN_PATH);
    if let Some(parent) = dropin.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    atomic_write_unmanaged(dropin, dropin_content().as_bytes())
        .map_err(|source| anyhow::anyhow!("failed to write {RMEM_DROPIN_PATH}: {source}"))?;
    Ok(())
}
