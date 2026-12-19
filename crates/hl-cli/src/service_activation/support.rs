//! Small activation helpers shared by the parent module.

use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

use super::DeployPaths;

/// Path where the systemd unit expects the daemon binary.
pub const DAEMON_BINARY: &str = "/usr/local/bin/homelab-d";

/// Returns true when the installed daemon binary exists at `path`.
#[must_use]
pub fn daemon_installed(path: &Path) -> bool {
    path.is_file()
}

/// Returns the install command shown to the operator when the binary is missing.
#[must_use]
pub fn install_command() -> String {
    format!("sudo install -m 0755 target/release/homelab-d {DAEMON_BINARY}")
}

/// Resolves the `homelab` user and group ids so cloudflared can read `0700` secrets.
///
/// Falls back to the Compose defaults when the `homelab` user does not exist on
/// the host, such as in test or CI sandboxes.
#[must_use]
pub fn homelab_uid_gid() -> (u32, u32) {
    hl_core::user_uid_gid("homelab").unwrap_or((999, 987))
}

pub(super) fn compose_command(paths: &DeployPaths, action: &str, tailscale_ip: &str) -> String {
    let (uid, gid) = homelab_uid_gid();
    format!(
        "sudo env TAILSCALE_IP={tailscale_ip} HOMELAB_UID={uid} HOMELAB_GID={gid} \
         docker compose -f {} {action}",
        paths.compose.display()
    )
}

pub(super) fn run_compose(paths: &DeployPaths, action: &str, tailscale_ip: &str) -> Result<()> {
    let (uid, gid) = homelab_uid_gid();
    let status = Command::new("docker")
        .arg("compose")
        .arg("-f")
        .arg(&paths.compose)
        .args(action.split_whitespace())
        .env("TAILSCALE_IP", tailscale_ip)
        .env("HOMELAB_UID", uid.to_string())
        .env("HOMELAB_GID", gid.to_string())
        .status()
        .context("failed to run docker compose")?;
    if !status.success() {
        bail!("docker compose {action} failed with {status}");
    }
    Ok(())
}

pub(super) fn run(program: &str, args: &[&OsStr]) -> Result<()> {
    let status = Command::new(program)
        .args(args)
        .status()
        .with_context(|| format!("failed to run {program}"))?;
    if !status.success() {
        bail!("command '{program}' failed with {status}");
    }
    Ok(())
}
