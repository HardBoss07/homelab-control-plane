//! Command and host-inspection helpers for real host operations.

use std::path::Path;
use std::process::Command;

use hl_core::PathLayout;

use super::super::exec::{OpOutcome, OpResult};

pub(super) fn tailscale_ip(root: &Path) -> Option<String> {
    let layout = PathLayout::new(root.to_path_buf());
    if let Ok(manifest) = hl_core::load_manifest(&layout) {
        let ip = manifest.node.tailscale_ip.trim();
        if !ip.is_empty() {
            return Some(ip.to_owned());
        }
    }
    let output = Command::new("tailscale").args(["ip", "-4"]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout)
        .ok()?
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

pub(super) fn systemctl(action: &str, unit: &str) -> OpResult {
    let args = vec![action.to_owned(), unit.to_owned()];
    match run("systemctl", &args, None, None) {
        Ok(()) => Ok(OpOutcome::Done),
        Err(message) if is_missing(&message) => Ok(OpOutcome::AlreadyAbsent),
        Err(message) => Err(message),
    }
}

pub(super) fn docker_output(args: &[&str]) -> Option<String> {
    let output = Command::new("docker").args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

pub(super) fn run(
    program: &str,
    args: &[String],
    workdir: Option<&Path>,
    env: Option<(&str, &str)>,
) -> Result<(), String> {
    let mut command = Command::new(program);
    command.args(args);
    if let Some(workdir) = workdir {
        command.current_dir(workdir);
    }
    if let Some((key, value)) = env {
        command.env(key, value);
    }
    let output = command
        .output()
        .map_err(|error| format!("failed to run {program}: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(format!(
        "{program} exited with {}: {}",
        output.status.code().unwrap_or(-1),
        stderr.trim()
    ))
}

pub(super) fn is_missing(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    message.contains("not found")
        || message.contains("no such")
        || message.contains("not loaded")
        || message.contains("not exist")
}
