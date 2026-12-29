//! Single source-of-truth ingress sync.
//!
//! Compiles the manifest-derived desired state once and pushes the identical
//! state to Traefik static and dynamic config, the local cloudflared
//! `config.yml`, and the remote Cloudflare tunnel ingress, zone DNS CNAME
//! records, and Access applications. This removes the split brain where
//! remote-managed tunnel config drifted away from local files.

use hl_core::{Manifest, PathLayout};

use crate::cloudflare::{
    DnsChange, DnsRecord, IngressProvider, MANAGED_ACCESS_APP_PREFIX, plan_dns_changes,
    plan_ingress,
};
use crate::error::{IngressError, IngressResult, SyncStage};
use crate::reconciler;
use crate::static_config::{write_cloudflared_config, write_static_config};
use crate::traefik::write_dynamic;

/// Per-hostname DNS reconciliation outcome within one sync run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DnsOutcome {
    /// A CNAME record was created.
    Created,
    /// An existing CNAME record was updated.
    Updated,
    /// The CNAME record already matched the desired state.
    Unchanged,
}

/// One hostname and its DNS reconciliation outcome.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostnameSyncStatus {
    pub hostname: String,
    pub outcome: DnsOutcome,
}

/// Summary of one full ingress sync run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngressSyncSummary {
    /// Tunnel id that was synced.
    pub tunnel_id: String,
    /// True when the tunnel already existed and was reused.
    pub tunnel_reused: bool,
    /// Every public-facing hostname synced, admin host included.
    pub hostnames: Vec<String>,
    /// Per-hostname DNS reconciliation outcomes.
    pub dns_status: Vec<HostnameSyncStatus>,
    /// True when the local cloudflared config.yml was rewritten.
    pub cloudflared_config_changed: bool,
}

/// Syncs the manifest-derived desired ingress to local files and Cloudflare.
///
/// Stages run in order: Traefik static and dynamic config, local cloudflared
/// config, remote tunnel ingress push, zone DNS CNAME records, and Access
/// applications. A failure at any stage returns a typed
/// `IngressError::SyncFailed` naming the exact stage and the retry command.
/// Partial progress is never swallowed.
pub async fn sync_ingress(
    layout: &PathLayout,
    manifest: &Manifest,
    tunnel_id: &str,
    provider: &dyn IngressProvider,
    tunnel_reused: bool,
) -> IngressResult<IngressSyncSummary> {
    sync_stage(
        SyncStage::TraefikConfig,
        write_static_config(layout, manifest),
    )?;
    sync_stage(SyncStage::TraefikConfig, write_dynamic(layout, manifest))?;
    let cloudflared_config_changed = sync_stage(
        SyncStage::LocalCloudflaredConfig,
        write_cloudflared_config(layout, manifest, tunnel_id),
    )?;

    let desired = plan_ingress(manifest, tunnel_id);

    let live = provider
        .get_tunnel_config(tunnel_id)
        .await
        .map_err(|error| sync_error(SyncStage::TunnelIngress, error))?;
    let drifted = match live {
        Some(live) => reconciler::check_tunnel_drift(&desired.tunnel, &live)
            .map_err(|error| sync_error(SyncStage::TunnelIngress, error))?
            .needs_repair(),
        None => true,
    };
    if drifted {
        provider
            .put_tunnel_config(tunnel_id, &desired.tunnel)
            .await
            .map_err(|error| sync_error(SyncStage::TunnelIngress, error))?;
    }

    let existing = provider
        .list_dns_records()
        .await
        .map_err(|error| sync_error(SyncStage::DnsRecord, error))?;
    let changes = plan_dns_changes(&desired.dns, &existing);
    let dns_status = dns_status_for(&desired.dns, &changes);
    for change in &changes {
        match change {
            DnsChange::Create(record) => provider
                .create_dns_record(record)
                .await
                .map_err(|error| named_dns_error(&record.name, error))?,
            DnsChange::Update { id, record } => provider
                .update_dns_record(id, record)
                .await
                .map_err(|error| named_dns_error(&record.name, error))?,
            DnsChange::Delete { id, name } => provider
                .delete_dns_record(id)
                .await
                .map_err(|error| named_dns_error(name, error))?,
        }
    }

    for policy in &desired.access {
        provider
            .put_access_policy(policy)
            .await
            .map_err(|error| sync_error(SyncStage::AccessPolicy, error))?;
    }
    // Revoke applications this control plane owns that are no longer desired.
    let live_apps = provider
        .list_access_applications()
        .await
        .map_err(|error| sync_error(SyncStage::AccessPolicy, error))?;
    for app in &live_apps {
        let managed = app.name.starts_with(MANAGED_ACCESS_APP_PREFIX);
        let wanted = desired
            .access
            .iter()
            .any(|policy| policy.name == app.name && policy.domain == app.domain);
        if managed && !wanted {
            provider
                .delete_access_application(&app.id)
                .await
                .map_err(|error| sync_error(SyncStage::AccessPolicy, error))?;
        }
    }

    let hostnames = desired
        .tunnel
        .config
        .ingress
        .iter()
        .filter_map(|rule| rule.hostname.clone())
        .collect();

    Ok(IngressSyncSummary {
        tunnel_id: tunnel_id.to_owned(),
        tunnel_reused,
        hostnames,
        dns_status,
        cloudflared_config_changed,
    })
}

fn sync_stage<T>(stage: SyncStage, result: IngressResult<T>) -> IngressResult<T> {
    result.map_err(|error| sync_error(stage, error))
}

fn sync_error(stage: SyncStage, source: IngressError) -> IngressError {
    let reason = source.to_string();
    IngressError::SyncFailed {
        stage,
        reason,
        source: Box::new(source),
        guidance: stage.retry_guidance(),
    }
}

fn named_dns_error(name: &str, source: IngressError) -> IngressError {
    let reason = format!("CNAME record for {name}: {source}");
    IngressError::SyncFailed {
        stage: SyncStage::DnsRecord,
        reason,
        source: Box::new(source),
        guidance: SyncStage::DnsRecord.retry_guidance(),
    }
}

fn dns_status_for(desired: &[DnsRecord], changes: &[DnsChange]) -> Vec<HostnameSyncStatus> {
    desired
        .iter()
        .map(|wanted| {
            let outcome = match changes.iter().find(|change| match change {
                DnsChange::Create(record) | DnsChange::Update { record, .. } => {
                    record.name == wanted.name
                }
                DnsChange::Delete { .. } => false,
            }) {
                Some(DnsChange::Create(_)) => DnsOutcome::Created,
                Some(DnsChange::Update { .. }) => DnsOutcome::Updated,
                _ => DnsOutcome::Unchanged,
            };
            HostnameSyncStatus {
                hostname: wanted.name.clone(),
                outcome,
            }
        })
        .collect()
}
