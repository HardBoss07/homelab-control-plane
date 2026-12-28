//! Optional QUIC buffer tuning offered during `hl-cli init`.
//!
//! cloudflared's QUIC transport needs larger `net.core.rmem_max` and
//! `net.core.wmem_max` than many Linux defaults provide. The doctor check
//! reports it as a warning; init offers the same fix and persists it as a
//! sysctl drop-in when running as root.

use std::fs;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result};
use hl_core::{QUIC_UDP_RMEM_MAX_KIB, atomic_write_unmanaged};

use crate::host_checks::is_root;
use crate::prompts::Prompt;

/// Procfs path of the UDP receive buffer ceiling.
pub const RMEM_MAX_PATH: &str = "/proc/sys/net/core/rmem_max";
/// Procfs path of the UDP send buffer ceiling.
pub const WMEM_MAX_PATH: &str = "/proc/sys/net/core/wmem_max";
/// Sysctl key tuned for the cloudflared QUIC receive buffer.
pub const RMEM_SYSCTL_KEY: &str = "net.core.rmem_max";
/// Sysctl key tuned for the cloudflared QUIC send buffer.
pub const WMEM_SYSCTL_KEY: &str = "net.core.wmem_max";
/// Byte ceiling QUIC needs, derived from the shared doctor constant.
pub const QUIC_BUFFER_TARGET_BYTES: u64 = QUIC_UDP_RMEM_MAX_KIB * 1024;
/// Drop-in installed by init when the operator accepts the tuning.
pub const RMEM_DROPIN_PATH: &str = "/etc/sysctl.d/99-homelab-quic.conf";
/// The two QUIC buffer sysctls, in the order they are reported and applied.
pub const QUIC_BUFFER_KEYS: [(&str, &str); 2] = [
    (RMEM_SYSCTL_KEY, RMEM_MAX_PATH),
    (WMEM_SYSCTL_KEY, WMEM_MAX_PATH),
];

/// Parses the numeric value reported by procfs or sysctl.
#[must_use]
pub fn parse_buffer_value(text: &str) -> Option<u64> {
    text.trim().parse::<u64>().ok()
}

/// Reads one buffer ceiling from procfs, returning None when unreadable.
#[must_use]
pub fn read_buffer_ceiling(path: &str) -> Option<u64> {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| parse_buffer_value(&text))
}

/// Returns true when a known current value is below the QUIC threshold.
#[must_use]
pub fn below_threshold(current: u64) -> bool {
    current < QUIC_BUFFER_TARGET_BYTES
}

/// Renders the persisted sysctl drop-in file for both QUIC buffer ceilings.
#[must_use]
pub fn dropin_content() -> String {
    format!(
        "{RMEM_SYSCTL_KEY} = {QUIC_BUFFER_TARGET_BYTES}\n{WMEM_SYSCTL_KEY} = {QUIC_BUFFER_TARGET_BYTES}\n"
    )
}

/// Returns the manual commands for a non-root or declined apply path.
#[must_use]
pub fn manual_commands() -> Vec<String> {
    vec![
        format!("sudo sysctl -w {RMEM_SYSCTL_KEY}={QUIC_BUFFER_TARGET_BYTES}"),
        format!("sudo sysctl -w {WMEM_SYSCTL_KEY}={QUIC_BUFFER_TARGET_BYTES}"),
        format!(
            "printf '%s\\n' '{rmem_key} = {target}' '{wmem_key} = {target}' | sudo tee {path}",
            rmem_key = RMEM_SYSCTL_KEY,
            wmem_key = WMEM_SYSCTL_KEY,
            target = QUIC_BUFFER_TARGET_BYTES,
            path = RMEM_DROPIN_PATH
        ),
        format!("sudo sysctl -p {RMEM_DROPIN_PATH}"),
    ]
}

/// Offers to raise and persist the QUIC buffer ceilings when either is below target.
pub fn offer_buffer_tuning(prompt: &mut dyn Prompt) -> Result<()> {
    let mut problems: Vec<String> = Vec::new();
    for (key, path) in QUIC_BUFFER_KEYS {
        match read_buffer_ceiling(path) {
            Some(current) if !below_threshold(current) => {}
            Some(current) => problems.push(format!(
                "{key} is {current} bytes; cloudflared QUIC needs at least {QUIC_BUFFER_TARGET_BYTES} bytes."
            )),
            None => problems.push(format!(
                "Could not read {path}; verify {key} is at least {QUIC_BUFFER_TARGET_BYTES} bytes \
                 with `sysctl {key}`."
            )),
        }
    }
    if problems.is_empty() {
        return Ok(());
    }
    for problem in &problems {
        prompt.message(problem)?;
    }
    if is_root() {
        let apply = prompt.confirm_default(
            &format!(
                "Raise the QUIC buffer ceilings to {QUIC_BUFFER_TARGET_BYTES} bytes now and \
                 persist them in {RMEM_DROPIN_PATH}?"
            ),
            true,
        )?;
        if apply {
            match apply_as_root() {
                Ok(()) => {
                    prompt.message(&format!(
                        "Applied {RMEM_SYSCTL_KEY} and {WMEM_SYSCTL_KEY}={QUIC_BUFFER_TARGET_BYTES} \
                         and wrote {RMEM_DROPIN_PATH}."
                    ))?;
                    return Ok(());
                }
                Err(error) => {
                    prompt.message(&format!(
                        "Could not apply the QUIC buffer tuning: {error}. Apply it manually:"
                    ))?;
                }
            }
        }
    } else {
        prompt.message(
            "Run these commands with sudo to raise both buffer ceilings and persist them:",
        )?;
    }
    for command in manual_commands() {
        prompt.message(&format!("  {command}"))?;
    }
    Ok(())
}

fn apply_as_root() -> Result<()> {
    for (key, _) in QUIC_BUFFER_KEYS {
        let spec = format!("{key}={QUIC_BUFFER_TARGET_BYTES}");
        let status = Command::new("sysctl")
            .args(["-w", &spec])
            .status()
            .context("failed to run sysctl")?;
        if !status.success() {
            anyhow::bail!("sysctl -w {spec} exited with {status}");
        }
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
