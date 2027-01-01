//! Centralized integration test tier classification and drift guard.

use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::runner::{run_cmd_with_offline, run_workspace_tests};

/// T1 pure-logic integration test targets.
const FAST_TARGETS: &[&str] = &[
    "backup_bootstrap",
    "backup_env",
    "backup_env_guard",
    "backup_hook_credentials",
    "backup_hook_env",
    "backup_lock",
    "backup_selection",
    "cli_prompts",
    "core_acme",
    "core_fnv",
    "core_host",
    "core_ownership",
    "core_shell",
    "core_workflow",
    "deploy_units",
    "docker_bind_mounts",
    "docker_cloudflared_reload",
    "docker_render",
    "docker_render_network",
    "docker_render_zero_touch",
    "env_partitioning",
    "health_gate",
    "image_pinning",
    "ingress_config",
    "ipc_contract",
    "manifest_validation",
    "plan_bind_dirs",
    "plan_env_drift",
    "plan_workflow",
    "preset_catalog",
    "preset_secret_metadata",
    "remediation",
    "rolling_tail",
    "security_permissions",
    "terminal_config",
    "terminal_config_policy",
    "validation",
];

/// T2 workflow integration test targets.
const WORKFLOW_TARGETS: &[&str] = &[
    "cli_workflow",
    "daemon_workflow",
    "disaster_recovery",
    "ingress_workflow",
    "inspect_workflow",
    "observability_mcp",
    "secrets_workflow",
    "verify_live",
    "web_console",
    "wipe_workflow",
    "wizard_workflow",
];

/// Dispatches a test tier after verifying the table matches disk targets.
pub fn test_tier(root: &Path, tier: &str) -> Result<()> {
    verify_table(root)?;
    match tier {
        "fast" => run_tier(root, "fast", FAST_TARGETS),
        "workflow" => run_tier(root, "workflow", WORKFLOW_TARGETS),
        "all" => {
            run_workspace_tests(root, true)?;
            println!("Tier all passed (workspace tests and doc tests).");
            Ok(())
        }
        other => bail!("unknown test tier `{other}`; expected fast, workflow, or all"),
    }
}

fn run_tier(root: &Path, name: &str, targets: &[&str]) -> Result<()> {
    println!("Running tier {name} ({} suite(s)).", targets.len());
    let mut args = vec!["test", "--locked", "-p", "homelab-tests"];
    for target in targets {
        args.push("--test");
        args.push(target);
    }
    run_cmd_with_offline(root, "cargo", &args, true)?;
    println!("Tier {name} passed ({} suite(s)).", targets.len());
    Ok(())
}

fn verify_table(root: &Path) -> Result<()> {
    let actual = discover_targets(root)?;
    let mut categorized = BTreeSet::new();
    for target in FAST_TARGETS.iter().chain(WORKFLOW_TARGETS.iter()) {
        if !categorized.insert((*target).to_string()) {
            bail!("tier table contains duplicate target `{target}`");
        }
    }
    let uncategorized: Vec<String> = actual.difference(&categorized).cloned().collect();
    let stale: Vec<String> = categorized.difference(&actual).cloned().collect();
    if uncategorized.is_empty() && stale.is_empty() {
        return Ok(());
    }
    if !uncategorized.is_empty() {
        eprintln!(
            "uncategorized integration test targets: {}",
            uncategorized.join(", ")
        );
    }
    if !stale.is_empty() {
        eprintln!("stale tier table targets: {}", stale.join(", "));
    }
    bail!(
        "tier table drift detected: {} uncategorized, {} stale",
        uncategorized.len(),
        stale.len()
    );
}

fn discover_targets(root: &Path) -> Result<BTreeSet<String>> {
    let tests_dir = root.join("tests").join("tests");
    let mut targets = BTreeSet::new();
    for entry in std::fs::read_dir(&tests_dir)
        .with_context(|| format!("failed to read directory {}", tests_dir.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            if path.join("main.rs").is_file()
                && let Some(name) = entry.file_name().to_str()
            {
                targets.insert(name.to_string());
            }
        } else if file_type.is_file()
            && path.extension().and_then(|ext| ext.to_str()) == Some("rs")
            && let Some(stem) = path.file_stem().and_then(|stem| stem.to_str())
        {
            targets.insert(stem.to_string());
        }
    }
    Ok(targets)
}
