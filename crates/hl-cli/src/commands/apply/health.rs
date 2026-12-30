//! Manifest, drift, and container health reporting for apply workflows.

use anyhow::Result;
use hl_core::terminal_config::{Role, paint, stdout_color_enabled};
use hl_core::{BYTES_PER_MIB, Manifest, PathLayout};
use hl_docker::{ContainerMetrics, DockerEngine};
use hl_ingress::{DriftStatus, check_local_drift};

use crate::prompts::Prompt;
use crate::util::read_manifest;

/// Prints manifest, drift, and container health status.
pub async fn run_status(layout: &PathLayout, prompt: &mut dyn Prompt) -> Result<()> {
    let manifest = read_manifest(layout)?;
    prompt.message(&format!(
        "Node {} | {} | tailscale {}",
        manifest.node.name, manifest.node.domain, manifest.node.tailscale_ip
    ))?;
    prompt.message(&format!("Stacks: {}", manifest.stacks.len()))?;

    let drift = check_local_drift(layout, &manifest)?;
    let drift_label = match &drift {
        DriftStatus::InSync { .. } => "in sync",
        DriftStatus::Missing { .. } => "missing",
        DriftStatus::Drifted { .. } => "drifted",
    };
    prompt.message(&format!("Traefik dynamic.yml: {drift_label}"))?;
    for name in manifest.stacks.keys() {
        let previous = super::rollback::restore_candidate(layout, name).is_some();
        prompt.message(&format!(
            "  {name}: rollback snapshot {}",
            if previous { "available" } else { "none" }
        ))?;
    }

    let engine = match DockerEngine::connect_local() {
        Ok(engine) => engine,
        Err(error) => {
            prompt.message(&format!("Docker Engine unavailable: {error}"))?;
            return Ok(());
        }
    };
    print_health_summary(&engine, &manifest, prompt).await
}

/// Prints a concise container health summary for every stack.
pub async fn print_health_summary(
    engine: &DockerEngine,
    manifest: &Manifest,
    prompt: &mut dyn Prompt,
) -> Result<()> {
    prompt.message("Health summary:")?;
    for name in manifest.stacks.keys() {
        match engine.stack_metrics(name).await {
            Ok(metrics) if metrics.is_empty() => {
                prompt.message(&format!("  {name}: no containers reported"))?;
            }
            Ok(metrics) => {
                for metric in metrics {
                    prompt.message(&format_metric(&metric))?;
                }
            }
            Err(error) => prompt.message(&format!("  {name}: {error}"))?,
        }
    }
    Ok(())
}

/// Formats one container status line, including exit codes and health context.
#[must_use]
pub fn format_metric(metric: &ContainerMetrics) -> String {
    let color = stdout_color_enabled(false);
    let status = if metric.status == "exited" {
        let code = metric
            .exit_code
            .map_or_else(|| "unknown".to_owned(), |value| value.to_string());
        let (verdict, role) = if metric.exit_code == Some(0) {
            ("OK", Role::Ok)
        } else {
            ("FAILED", Role::Fail)
        };
        format!("exited ({code}) {}", paint(role, verdict, color))
    } else {
        metric.status.clone()
    };
    let health = match metric.health.as_deref() {
        Some(value) => {
            let role = match value {
                "healthy" => Role::Ok,
                "unhealthy" => Role::Fail,
                _ => Role::Warn,
            };
            format!("health={}", paint(role, value, color))
        }
        None => "health=none (no Docker HEALTHCHECK configured)".to_owned(),
    };
    format!(
        "  {}: {} {} cpu={:.1}% mem={} MiB",
        metric.name,
        status,
        health,
        metric.cpu_percent,
        metric.memory_bytes / BYTES_PER_MIB
    )
}
