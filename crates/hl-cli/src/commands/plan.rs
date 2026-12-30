//! Read-only execution plan: ingress, Cloudflare DNS, and compose recreations.

use anyhow::Result;
use hl_core::terminal_config::{
    MARK_ADDED, MARK_CHANGED, MARK_REMOVED, Role, paint, stdout_color_enabled,
};
use hl_core::{Manifest, PathLayout};
use hl_secrets::VaultData;
use serde::Serialize;

use super::vault::load_vault_optional;
use crate::util::read_manifest;

pub use hl_docker::StackPlan;
pub use hl_ingress::{DnsChangePlan, DnsPlan, IngressPlan};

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

/// Builds the plan, optionally prints JSON, and returns the process exit code.
pub async fn run(layout: &PathLayout, json: bool, detailed_exitcode: bool) -> Result<i32> {
    let manifest = read_manifest(layout)?;
    let vault = load_vault_optional(layout)?;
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
    let ingress = hl_ingress::plan_ingress_diff(layout, manifest)?;
    let dns = hl_ingress::plan_dns(manifest, vault).await;
    let stacks = hl_docker::plan_stacks(
        layout,
        manifest
            .stacks
            .iter()
            .map(|(name, stack)| (name.as_str(), stack)),
        vault,
    )?;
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
    let color = stdout_color_enabled(false);
    let added = paint(Role::Ok, &MARK_ADDED.to_string(), color);
    let changed = paint(Role::Warn, &MARK_CHANGED.to_string(), color);
    let removed = paint(Role::Fail, &MARK_REMOVED.to_string(), color);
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
        lines.push(format!("  {added} router {key}"));
    }
    for key in &report.ingress.routers_changed {
        lines.push(format!("  {changed} router {key}"));
    }
    for key in &report.ingress.routers_removed {
        lines.push(format!("  {removed} router {key}"));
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
                lines.push(format!("      {added} {dir}"));
            }
        }
    }
    lines.push(if report.changed {
        paint(Role::Warn, "Plan: changes pending.", color)
    } else {
        paint(Role::Ok, "Plan: no changes.", color)
    });
    Ok(lines.join("\n"))
}

fn flag(changed: bool) -> &'static str {
    if changed { "changed" } else { "same" }
}
