//! Live container state inspection for the stack inventory endpoint.

use std::collections::HashMap;
use std::process::Command;

use hl_core::{PathLayout, StackConfig};

use crate::deploy::resolve_invocation;

/// Collects live container state for every stack without failing the caller.
#[must_use]
pub fn collect_stack_states(
    layout: &PathLayout,
    stacks: &[(String, StackConfig)],
) -> HashMap<String, String> {
    stacks
        .iter()
        .map(|(name, config)| (name.clone(), docker_stack_state(layout, name, config)))
        .collect()
}

/// Inspects one stack through Docker Compose and Docker inspect.
///
/// Any spawn, exit-status, or parse failure degrades to `"unknown"` so the
/// listing endpoint stays reliable when Docker is unavailable.
#[must_use]
pub fn docker_stack_state(layout: &PathLayout, stack_name: &str, stack: &StackConfig) -> String {
    let invocation = resolve_invocation(layout, stack_name, stack);
    let mut ps_args = invocation.args_prefix();
    ps_args.extend(["ps".to_owned(), "-q".to_owned()]);
    let ps = match Command::new("docker")
        .args(&ps_args)
        .current_dir(&invocation.workdir)
        .output()
    {
        Ok(output) if output.status.success() => output,
        _ => return "unknown".to_owned(),
    };
    let containers: Vec<String> = String::from_utf8_lossy(&ps.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    if containers.is_empty() {
        return "stopped".to_owned();
    }
    let format = "{{.State.Status}}|{{if .State.Health}}{{.State.Health.Status}}{{end}}";
    let mut inspect_args = vec![
        "inspect".to_owned(),
        "--format".to_owned(),
        format.to_owned(),
    ];
    inspect_args.extend(containers);
    let inspect = match Command::new("docker").args(&inspect_args).output() {
        Ok(output) if output.status.success() => output,
        _ => return "unknown".to_owned(),
    };
    let stdout = String::from_utf8_lossy(&inspect.stdout);
    if stdout.trim().is_empty() {
        return "unknown".to_owned();
    }
    classify_state_output(&stdout)
}

/// Classifies `docker inspect` output with one `state|health` line per container.
#[must_use]
pub fn classify_state_output(stdout: &str) -> String {
    let states: Vec<(&str, &str)> = stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .filter_map(|line| {
            let mut parts = line.splitn(2, '|');
            let state = parts.next().unwrap_or("").trim();
            if state.is_empty() {
                return None;
            }
            let health = parts.next().unwrap_or("").trim();
            Some((state, health))
        })
        .collect();
    if states.is_empty() {
        return "stopped".to_owned();
    }
    if !states.iter().any(|(state, _)| *state == "running") {
        if states.iter().any(|(state, _)| *state == "restarting") {
            return "restarting".to_owned();
        }
        return "stopped".to_owned();
    }
    if !states.iter().all(|(state, _)| *state == "running") {
        return "degraded".to_owned();
    }
    if states.iter().any(|(_, health)| *health == "unhealthy") {
        return "unhealthy".to_owned();
    }
    if states.iter().any(|(_, health)| *health == "starting") {
        return "starting".to_owned();
    }
    if states.iter().any(|(_, health)| *health == "healthy") {
        return "healthy".to_owned();
    }
    "running".to_owned()
}
