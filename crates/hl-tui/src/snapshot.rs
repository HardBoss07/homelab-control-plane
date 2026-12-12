//! Builds dashboard snapshots from the manifest, daemon state, and Docker metrics.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use hl_core::{Exposure, Manifest, PathLayout};
use hl_docker::ContainerMetrics;
use homelab_d::DaemonState;

use crate::dashboard::{DaemonView, DashboardSnapshot, DeploymentView, RouteView, StackHealth};

/// Builds a snapshot from already collected sources.
#[must_use]
pub fn snapshot_from_sources(
    manifest: &Manifest,
    state: &DaemonState,
    metrics: &BTreeMap<String, Vec<ContainerMetrics>>,
) -> DashboardSnapshot {
    let stacks = manifest
        .stacks
        .keys()
        .map(|name| {
            let stack_metrics = metrics.get(name).map_or(&[][..], Vec::as_slice);
            StackHealth::from_metrics(name, stack_metrics)
        })
        .collect();

    let routes = manifest
        .stacks
        .values()
        .flat_map(|stack| stack.routes.iter())
        .map(|route| RouteView {
            domain: domain_for(manifest, &route.subdomain),
            service: route.service.clone(),
            exposure: exposure_label(route.exposure).to_owned(),
            path_prefix: route.path_prefix.clone(),
        })
        .collect();

    let mut deployments: Vec<DeploymentView> = state
        .deployments
        .iter()
        .filter_map(|(stack, history)| {
            history.last().map(|record| DeploymentView {
                stack: stack.clone(),
                image: record.image.clone(),
                digest: record.digest.clone(),
                timestamp: record.timestamp,
            })
        })
        .collect();
    deployments.sort_by_key(|left| std::cmp::Reverse(left.timestamp));

    DashboardSnapshot {
        daemon: DaemonView {
            last_reconcile: state.last_reconcile,
            last_backup: state.last_backup,
            last_verify: state.last_verify,
            verified_snapshots: state.verified_snapshots,
            os_updates: homelab_d::os_update_status(),
        },
        stacks,
        routes,
        deployments,
        logs: Vec::new(),
        focus: crate::dashboard::Focus::Health,
        log_scroll: 0,
    }
}

/// Loads the manifest and daemon state from a `PathLayout`.
pub fn load_snapshot(layout: &PathLayout) -> Result<DashboardSnapshot> {
    let path = layout.manifest_path();
    let text = std::fs::read_to_string(&path)
        .with_context(|| format!("failed to read manifest at {}", path.display()))?;
    let manifest = Manifest::from_toml_str(&text).context("failed to parse homelab.toml")?;
    let state = DaemonState::load(layout).context("failed to load runtime/state.json")?;
    Ok(snapshot_from_sources(&manifest, &state, &BTreeMap::new()))
}

fn domain_for(manifest: &Manifest, subdomain: &str) -> String {
    if subdomain.trim().is_empty() {
        manifest.node.domain.clone()
    } else {
        format!("{subdomain}.{}", manifest.node.domain)
    }
}

/// Returns the short badge label for an exposure tier.
#[must_use]
pub fn exposure_label(exposure: Exposure) -> &'static str {
    match exposure {
        Exposure::Public => "[PUBLIC]",
        Exposure::ZeroTrust => "[ZERO-TRUST]",
        Exposure::Tailscale => "[TAILSCALE]",
        Exposure::Internal => "[INTERNAL]",
    }
}
