//! Shared assembly of the core ingress cloudflared reload command.
//!
//! The daemon scheduler and the CLI ingress sync both reload the core
//! ingress cloudflared container after the generated configuration changes.
//! This module owns the single command assembly so the two callers cannot
//! drift on flags, environment, or fallback behavior. Callers keep process
//! execution and their own policy gates: the daemon logs a resolution error
//! and falls back to a plain restart, the CLI fails loudly.

use std::path::PathBuf;

use hl_core::{
    COMPOSE_STANDALONE_FILE_NAME, CORE_INGRESS_CLOUDFLARED_SERVICE, CORE_INGRESS_PROJECT, Manifest,
    PathLayout, core_ingress_container_name, homelab_uid_gid,
};

use crate::error::{DockerError, DockerResult};

/// Compose-created container name of the core ingress cloudflared service.
#[must_use]
pub fn core_cloudflared_container_name() -> String {
    core_ingress_container_name(CORE_INGRESS_CLOUDFLARED_SERVICE)
}

/// Path of the installed core ingress Compose file.
#[must_use]
pub fn core_ingress_compose_path(layout: &PathLayout) -> PathBuf {
    layout
        .root()
        .join("deploy")
        .join(CORE_INGRESS_PROJECT)
        .join(COMPOSE_STANDALONE_FILE_NAME)
}

/// Builds the plain container restart used as the reload fallback.
#[must_use]
pub fn core_cloudflared_restart_command() -> tokio::process::Command {
    let mut command = tokio::process::Command::new("docker");
    command.args(["restart", core_cloudflared_container_name().as_str()]);
    command
}

/// Builds the cloudflared reload command for the core ingress stack.
///
/// Prefers the installed Compose file so the homelab uid and gid mapping is
/// reapplied, and falls back to a plain container restart when the deploy
/// template is absent. Fails with a typed error when the `homelab` service
/// account cannot be resolved, so no caller substitutes a fabricated
/// uid/gid pair.
pub fn core_cloudflared_command(
    layout: &PathLayout,
    manifest: &Manifest,
) -> DockerResult<tokio::process::Command> {
    let compose = core_ingress_compose_path(layout);
    if !compose.is_file() {
        return Ok(core_cloudflared_restart_command());
    }
    let (uid, gid) = homelab_uid_gid().map_err(DockerError::Core)?;
    let mut command = tokio::process::Command::new("docker");
    command
        .args(["compose", "-f"])
        .arg(&compose)
        .args([
            "up",
            "-d",
            "--force-recreate",
            CORE_INGRESS_CLOUDFLARED_SERVICE,
        ])
        .env("TAILSCALE_IP", &manifest.node.tailscale_ip)
        .env("HOMELAB_UID", uid.to_string())
        .env("HOMELAB_GID", gid.to_string());
    Ok(command)
}
