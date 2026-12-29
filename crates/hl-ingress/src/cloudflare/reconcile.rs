//! Applies desired Cloudflare state and revokes stale Access applications.

use hl_core::Manifest;

use super::{
    DnsChange, IngressProvider, MANAGED_ACCESS_APP_PREFIX, ReconcileReport, plan_dns_changes,
    plan_ingress,
};
use crate::error::IngressResult;

/// Applies the desired Cloudflare state and returns the applied changes.
pub async fn reconcile(
    provider: &dyn IngressProvider,
    manifest: &Manifest,
    tunnel_id: &str,
) -> IngressResult<ReconcileReport> {
    let desired = plan_ingress(manifest, tunnel_id);
    let live = provider.get_tunnel_config(tunnel_id).await?;
    let tunnel_drifted = match live {
        Some(live) => crate::reconciler::check_tunnel_drift(&desired.tunnel, &live)?.needs_repair(),
        None => true,
    };
    if tunnel_drifted {
        provider
            .put_tunnel_config(tunnel_id, &desired.tunnel)
            .await?;
    }

    let existing = provider.list_dns_records().await?;
    let changes = plan_dns_changes(&desired.dns, &existing);
    for change in &changes {
        match change {
            DnsChange::Create(record) => provider.create_dns_record(record).await?,
            DnsChange::Update { id, record } => provider.update_dns_record(id, record).await?,
            DnsChange::Delete { id, .. } => provider.delete_dns_record(id).await?,
        }
    }

    for policy in &desired.access {
        provider.put_access_policy(policy).await?;
    }
    // Revoke applications this control plane owns that are no longer desired.
    // The name prefix keeps unrelated dashboard-managed apps untouched; legacy
    // unprefixed apps from older releases are left for manual cleanup.
    let live_apps = provider.list_access_applications().await?;
    for app in &live_apps {
        let managed = app.name.starts_with(MANAGED_ACCESS_APP_PREFIX);
        let wanted = desired
            .access
            .iter()
            .any(|policy| policy.name == app.name && policy.domain == app.domain);
        if managed && !wanted {
            provider.delete_access_application(&app.id).await?;
        }
    }

    Ok(ReconcileReport {
        tunnel_rules: desired.tunnel.config.ingress.len(),
        dns_changes: changes,
        access_policies: desired.access.len(),
    })
}
