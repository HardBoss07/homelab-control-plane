//! CI gate orchestration with fail-fast and fail-late summary modes.

use std::path::Path;

use anyhow::{Result, bail};

use crate::arch_lint;
use crate::deny;
use crate::error::CommandFailed;
use crate::js;
use crate::runner;

pub struct CiOptions {
    pub require_deny: bool,
    pub include_release: bool,
    pub include_online: bool,
    pub online_retries: u64,
    pub continue_on_error: bool,
}

struct Gate {
    name: &'static str,
    ok: bool,
    code: i32,
}

fn record(
    gates: &mut Vec<Gate>,
    name: &'static str,
    result: Result<()>,
    continue_on_error: bool,
) -> Result<()> {
    match result {
        Ok(()) => {
            gates.push(Gate {
                name,
                ok: true,
                code: 0,
            });
            Ok(())
        }
        Err(error) if continue_on_error => {
            let code = error
                .downcast_ref::<CommandFailed>()
                .map_or(1, CommandFailed::code);
            eprintln!("gate {name} failed (exit {code}): {error}");
            gates.push(Gate {
                name,
                ok: false,
                code,
            });
            Ok(())
        }
        Err(error) => Err(error),
    }
}

fn summary(gates: &[Gate]) -> bool {
    println!("CI gate summary:");
    for gate in gates {
        let status = if gate.ok { "PASS" } else { "FAIL" };
        println!("  {:<15} {} (exit {})", gate.name, status, gate.code);
    }
    gates.iter().all(|gate| gate.ok)
}

/// Runs the full CI gate: offline checks first, then advisory and online gates.
pub fn run_ci(root: &Path, options: CiOptions) -> Result<()> {
    let mut gates = Vec::new();
    let late = options.continue_on_error;
    record(
        &mut gates,
        "arch",
        arch_lint::verify_architecture(root),
        late,
    )?;
    record(&mut gates, "fmt", runner::check_fmt(root, true), late)?;
    record(&mut gates, "scripts", runner::check_scripts(root), late)?;
    record(&mut gates, "js", js::run_js(root), late)?;
    record(&mut gates, "clippy", runner::run_clippy(root, true), late)?;
    record(
        &mut gates,
        "test",
        runner::run_workspace_tests(root, true),
        late,
    )?;
    record(
        &mut gates,
        "deny-policy",
        deny::check_policy(root, options.require_deny),
        late,
    )?;
    if options.include_release {
        record(
            &mut gates,
            "release",
            runner::run_release_build(root, true),
            late,
        )?;
    }
    record(
        &mut gates,
        "deny-advisories",
        deny::check_advisories(root, options.require_deny),
        late,
    )?;
    if options.include_online {
        record(
            &mut gates,
            "online",
            runner::run_online_checks(root, options.online_retries),
            late,
        )?;
    }
    if late && !summary(&gates) {
        let failed = gates.iter().filter(|gate| !gate.ok).count();
        bail!("CI failed with {failed} gate(s)");
    }
    Ok(())
}

/// Runs the fully offline CI gate, optionally skipping JS checks.
pub fn run_ci_offline(root: &Path, skip_js: bool, require_deny: bool) -> Result<()> {
    let mut gates = Vec::new();
    let late = false;
    record(
        &mut gates,
        "arch",
        arch_lint::verify_architecture(root),
        late,
    )?;
    record(&mut gates, "fmt", runner::check_fmt(root, true), late)?;
    record(&mut gates, "scripts", runner::check_scripts(root), late)?;
    if !skip_js {
        record(&mut gates, "js", js::run_js(root), late)?;
    }
    record(&mut gates, "clippy", runner::run_clippy(root, true), late)?;
    record(
        &mut gates,
        "test",
        runner::run_workspace_tests(root, true),
        late,
    )?;
    record(
        &mut gates,
        "deny-policy",
        deny::check_policy(root, require_deny),
        late,
    )?;
    Ok(())
}
