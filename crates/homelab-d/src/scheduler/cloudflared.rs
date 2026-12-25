//! core-ingress reload after the generated cloudflared configuration changes.

use hl_core::Manifest;

use crate::context::DaemonContext;

/// Recreates cloudflared after its local configuration changed.
///
/// Prefers the installed Compose file so the homelab uid/gid mapping is
/// reapplied. Falls back to a plain restart when the deploy template is absent
/// or the `homelab` service account cannot be resolved; the resolution error
/// is logged instead of substituting a fabricated uid/gid pair. A missing or
/// stopped container is not a reconciliation failure: the daemon may start
/// before core ingress, and the next pass retries the restart.
pub async fn reload(context: &DaemonContext, manifest: &Manifest) {
    let container = hl_docker::core_cloudflared_container_name();
    let layout = context.layout().clone();
    let manifest = manifest.clone();
    let mut command = match tokio::task::spawn_blocking(move || {
        hl_docker::core_cloudflared_command(&layout, &manifest)
    })
    .await
    {
        Ok(Ok(command)) => command,
        Ok(Err(error)) => {
            tracing::error!(
                %error,
                container = %container,
                "cloudflared service account unresolved; restarting without uid/gid mapping"
            );
            hl_docker::core_cloudflared_restart_command()
        }
        Err(error) => {
            tracing::error!(
                %error,
                container = %container,
                "cloudflared reload command assembly failed; restarting without uid/gid mapping"
            );
            hl_docker::core_cloudflared_restart_command()
        }
    };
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
