//! Read-only execution plan: ingress, Cloudflare DNS, and compose recreations.

mod dns;
mod ingress;

use std::path::Path;

use anyhow::{Context, Result};
use hl_core::{Manifest, PathLayout, StackConfig};
use hl_docker::{
    ComposeStrategy, missing_bind_dirs, override_file_path, render_compose_yaml,
    standalone_file_path,
};
use hl_secrets::VaultData;
use serde::Serialize;

use crate::util::read_manifest;

pub use dns::{DnsChangePlan, DnsPlan};
pub use ingress::IngressPlan;

/// Exit code reported when `--detailed-exitcode` is set and the plan is not empty.
pub const EXIT_CHANGED: i32 = 2;

/// Complete deterministic plan document.
#[derive(Debug, Clone, Serialize)]
pub struct PlanReport {
    pub changed: bool,
    pub ingress: IngressPlan,
    pub dns: DnsPlan,
    pub stacks: Vec<StackPlan>,
}

/// Per-stack recreation verdict derived from rendered files only.
#[derive(Debug, Clone, Serialize)]
pub struct StackPlan {
    pub stack: String,
    pub compose_changed: bool,
    pub env_changed: bool,
    pub recreate: bool,
    /// Bind source directories under the data root that are missing on the
    /// host and that `apply` creates before `docker compose up`.
    pub missing_bind_dirs: Vec<String>,
}

/// Builds the plan, optionally prints JSON, and returns the process exit code.
pub async fn run(layout: &PathLayout, json: bool, detailed_exitcode: bool) -> Result<i32> {
    let manifest = read_manifest(layout)?;
    let vault = load_vault(layout)?;
    let report = build(layout, &manifest, &vault).await?;
    println!("{}", render(&report, json)?);
    if detailed_exitcode && report.changed {
        Ok(EXIT_CHANGED)
    } else {
        Ok(0)
    }
}

/// Computes the plan without writing files or mutating remote state.
pub async fn build(
    layout: &PathLayout,
    manifest: &Manifest,
    vault: &VaultData,
) -> Result<PlanReport> {
    let ingress = ingress::build(layout, manifest)?;
    let dns = dns::plan(manifest, vault).await;
    let stacks = stack_plans(layout, manifest, vault)?;
    let changed =
        !ingress.is_empty() || !dns.changes.is_empty() || stacks.iter().any(|stack| stack.recreate);
    Ok(PlanReport {
        changed,
        ingress,
        dns,
        stacks,
    })
}

/// Renders the plan as human-readable text or pretty JSON.
///
/// Serialization failures propagate so a JSON request never prints an empty
/// document in place of the plan.
pub fn render(report: &PlanReport, json: bool) -> Result<String> {
    if json {
        return Ok(serde_json::to_string_pretty(report)?);
    }
    let mut lines = Vec::new();
    lines.push(format!(
        "Traefik ingress: {} added, {} changed, {} removed",
        report.ingress.routers_added.len() + report.ingress.services_added.len(),
        report.ingress.routers_changed.len() + report.ingress.services_changed.len(),
        report.ingress.routers_removed.len() + report.ingress.services_removed.len()
    ));
    if !report.ingress.current_present {
        lines.push("  dynamic.yml does not exist yet".to_owned());
    }
    for key in &report.ingress.routers_added {
        lines.push(format!("  + router {key}"));
    }
    for key in &report.ingress.routers_changed {
        lines.push(format!("  ~ router {key}"));
    }
    for key in &report.ingress.routers_removed {
        lines.push(format!("  - router {key}"));
    }

    if report.dns.skipped {
        lines.push(format!(
            "Cloudflare DNS: skipped ({})",
            report.dns.reason.as_deref().unwrap_or("unavailable")
        ));
    } else {
        lines.push(format!(
            "Cloudflare DNS: {} change(s)",
            report.dns.changes.len()
        ));
        for change in &report.dns.changes {
            lines.push(format!("  {} {}", change.action, change.name));
        }
    }

    lines.push("Stacks:".to_owned());
    for stack in &report.stacks {
        if stack.recreate {
            lines.push(format!(
                "  {}: recreate (compose {}, env {})",
                stack.stack,
                flag(stack.compose_changed),
                flag(stack.env_changed)
            ));
        } else {
            lines.push(format!("  {}: up to date", stack.stack));
        }
        if !stack.missing_bind_dirs.is_empty() {
            lines.push(format!(
                "    {} bind source dir(s) missing, apply will create",
                stack.missing_bind_dirs.len()
            ));
            for dir in &stack.missing_bind_dirs {
                lines.push(format!("      + {dir}"));
            }
        }
    }
    lines.push(if report.changed {
        "Plan: changes pending.".to_owned()
    } else {
        "Plan: no changes.".to_owned()
    });
    Ok(lines.join("\n"))
}

fn flag(changed: bool) -> &'static str {
    if changed { "changed" } else { "same" }
}

fn load_vault(layout: &PathLayout) -> Result<VaultData> {
    if !layout.vault_path().is_file() {
        return Ok(VaultData::new());
    }
    let identity = crate::identity::load_identity(layout)?;
    Ok(hl_secrets::load_vault_or_default(layout, &identity)?)
}

fn stack_plans(
    layout: &PathLayout,
    manifest: &Manifest,
    vault: &VaultData,
) -> Result<Vec<StackPlan>> {
    let mut plans = Vec::new();
    for (name, stack) in &manifest.stacks {
        let (strategy, yaml) = render_compose_yaml(layout, name, stack)
            .with_context(|| format!("failed to render compose for '{name}'"))?;
        let target = match strategy {
            ComposeStrategy::Override => override_file_path(layout, name),
            ComposeStrategy::Standalone => standalone_file_path(layout, name),
        };
        let compose_changed = read(&target).as_deref() != Some(yaml.as_str());
        let env_changed = env_changed(layout, name, stack, vault)?;
        // The rendered Compose file lives in the runtime stack directory, so
        // that directory is the base for resolving relative bind sources.
        let base_dir = target.parent().unwrap_or(Path::new("/"));
        let missing_bind_dirs = missing_bind_dirs(layout, &yaml, base_dir)
            .with_context(|| format!("failed to scan bind mounts for '{name}'"))?;
        plans.push(StackPlan {
            stack: name.clone(),
            compose_changed,
            env_changed,
            recreate: compose_changed || env_changed,
            missing_bind_dirs,
        });
    }
    Ok(plans)
}

fn env_changed(
    layout: &PathLayout,
    name: &str,
    stack: &StackConfig,
    vault: &VaultData,
) -> Result<bool> {
    let values = vault.stack_values(name);
    let entries: Vec<(String, String)> = stack
        .secrets
        .iter()
        .filter_map(|key| {
            values
                .and_then(|map| map.get(key))
                .map(|value| (key.clone(), value.to_string()))
        })
        .collect();
    let expected = hl_secrets::render_env_file(&entries)?;
    let target = layout.stack_env_file(name);
    Ok(read(&target).as_deref() != Some(expected.as_str()))
}

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}
