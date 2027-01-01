//! Offline dependency policy checks and network advisory checks.

use std::path::Path;

use anyhow::{Result, bail};

use crate::runner::{cargo_subcommand_available, run_cmd_with_offline};

const POLICY_CHECKS: [&str; 7] = [
    "deny",
    "--offline",
    "--locked",
    "check",
    "bans",
    "licenses",
    "sources",
];

fn ensure_available(required: bool, label: &str) -> Result<bool> {
    if cargo_subcommand_available("deny") {
        return Ok(true);
    }
    if required {
        bail!("cargo-deny is required but not installed");
    }
    eprintln!("cargo-deny is not installed; skipping {label}");
    Ok(false)
}

/// Runs bans, licenses, and sources checks without fetching remote data.
pub fn check_policy(root: &Path, required: bool) -> Result<()> {
    if !ensure_available(required, "dependency policy check")? {
        return Ok(());
    }
    run_cmd_with_offline(root, "cargo", &POLICY_CHECKS, true)
}

/// Runs the network-dependent RustSec advisory database check.
pub fn check_advisories(root: &Path, required: bool) -> Result<()> {
    if !ensure_available(required, "advisory check")? {
        return Ok(());
    }
    run_cmd_with_offline(
        root,
        "cargo",
        &["deny", "--locked", "check", "advisories"],
        false,
    )
}
