//! core-ingress reload after the generated cloudflared configuration changes.

use hl_core::Manifest;

use crate::context::DaemonContext;

/// Recreates cloudflared after its local configuration changed.
///
/// Prefers the installed Compose file so the homelab uid/gid mapping is
/// reapplied. Falls back to a plain restart when the deploy template is absent.
/// A missing or stopped container is not a reconciliation failure: the daemon
/// may start before core ingress, and the next pass retries the restart.
pub async fn reload(context: &DaemonContext, manifest: &Manifest) {
    let container = hl_core::core_ingress_container_name(hl_core::CORE_INGRESS_CLOUDFLARED_SERVICE);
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
        command.args(["restart", container.as_str()]);
    }
    match command.output().await {
        Ok(output) if output.status.success() => {
            tracing::info!(container = %container, "reloaded cloudflared configuration");
        }
        Ok(output) => tracing::warn!(
            container = %container,
            stderr = %String::from_utf8_lossy(&output.stderr).trim(),
            "cloudflared reload failed"
        ),
        Err(error) => tracing::warn!(%error, "failed to run docker for cloudflared"),
    }
}
