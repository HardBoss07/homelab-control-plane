//! core-ingress reload after the generated cloudflared configuration changes.

use hl_core::Manifest;

use crate::context::DaemonContext;

/// Container name created by the `core-ingress` Compose project.
pub const CLOUDFLARED_CONTAINER: &str = "core-ingress-cloudflared-1";

/// Recreates cloudflared after its local configuration changed.
///
/// Prefers the installed Compose file so the homelab uid/gid mapping is
/// reapplied. Falls back to a plain restart when the deploy template is absent.
/// A missing or stopped container is not a reconciliation failure: the daemon
/// may start before core ingress, and the next pass retries the restart.
pub async fn reload(context: &DaemonContext, manifest: &Manifest) {
    let compose = context
        .layout()
        .root()
        .join("deploy")
        .join("core-ingress")
        .join("compose.yml");
    let mut command = tokio::process::Command::new("docker");
    if compose.is_file() {
        let (uid, gid) = hl_core::user_uid_gid("homelab").unwrap_or((999, 987));
        command
            .args(["compose", "-f"])
            .arg(&compose)
            .args(["up", "-d", "--force-recreate", "cloudflared"])
            .env("TAILSCALE_IP", &manifest.node.tailscale_ip)
            .env("HOMELAB_UID", uid.to_string())
            .env("HOMELAB_GID", gid.to_string());
    } else {
        command.args(["restart", CLOUDFLARED_CONTAINER]);
    }
    match command.output().await {
        Ok(output) if output.status.success() => {
            tracing::info!(
                container = CLOUDFLARED_CONTAINER,
                "reloaded cloudflared configuration"
            );
        }
        Ok(output) => tracing::warn!(
            container = CLOUDFLARED_CONTAINER,
            stderr = %String::from_utf8_lossy(&output.stderr).trim(),
            "cloudflared reload failed"
        ),
        Err(error) => tracing::warn!(%error, "failed to run docker for cloudflared"),
    }
}
