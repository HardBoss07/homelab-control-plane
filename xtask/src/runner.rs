use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};

use crate::error::CommandFailed;

/// Resolves the workspace root directory from `CARGO_MANIFEST_DIR`.
pub fn workspace_root() -> Result<PathBuf> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = manifest_dir
        .parent()
        .context("xtask manifest must reside directly inside workspace root")?;
    Ok(root.to_path_buf())
}

/// Runs a subprocess in `cwd` and fails if the exit status is non-zero.
pub fn run_cmd(cwd: &Path, program: &str, args: &[&str]) -> Result<()> {
    run_cmd_with_offline(cwd, program, args, false)
}

pub(crate) fn run_cmd_with_offline(
    cwd: &Path,
    program: &str,
    args: &[&str],
    offline: bool,
) -> Result<()> {
    let mut command = Command::new(program);
    command.args(args).current_dir(cwd);
    if offline {
        command.env("CARGO_NET_OFFLINE", "true");
    }
    let status = command
        .status()
        .with_context(|| format!("failed to spawn `{program}`"))?;

    if !status.success() {
        return Err(CommandFailed::new(
            format!(
                "command `{program} {}` exited with status {status}",
                args.join(" ")
            ),
            status.code(),
        )
        .into());
    }

    Ok(())
}

/// Runs a repository script with bash and passthrough arguments.
pub fn run_script(cwd: &Path, script: &str, args: &[String]) -> Result<()> {
    let status = Command::new("bash")
        .arg(script)
        .args(args)
        .current_dir(cwd)
        .status()
        .with_context(|| format!("failed to spawn bash {script}"))?;
    if !status.success() {
        return Err(CommandFailed::new(
            format!("script `{script}` exited with status {status}"),
            status.code(),
        )
        .into());
    }
    Ok(())
}

/// Runs `cargo deny check`, skipping when absent unless `required` is true.
pub fn check_dependencies(root: &Path, offline: bool, required: bool) -> Result<()> {
    if !cargo_subcommand_available("deny") {
        if required {
            bail!("cargo-deny is required but not installed");
        }
        eprintln!("cargo-deny is not installed; skipping dependency policy check");
        return Ok(());
    }
    run_cmd_with_offline(root, "cargo", &["deny", "check"], offline)
}

pub(crate) fn cargo_subcommand_available(subcommand: &str) -> bool {
    Command::new("cargo")
        .args([subcommand, "--version"])
        .output()
        .is_ok_and(|output| output.status.success())
}

/// Checks Rust formatting across the workspace without modifying files.
pub fn check_fmt(root: &Path, offline: bool) -> Result<()> {
    run_cmd_with_offline(root, "cargo", &["fmt", "--all", "--", "--check"], offline)
}

/// Checks shell script syntax under `scripts/` using `bash -n`.
pub fn check_scripts(root: &Path) -> Result<()> {
    let scripts_dir = root.join("scripts");
    if !scripts_dir.is_dir() {
        return Ok(());
    }
    let mut scripts = Vec::new();
    collect_shell_scripts(&scripts_dir, &mut scripts)?;
    scripts.sort();
    for script in &scripts {
        let status = Command::new("bash")
            .arg("-n")
            .arg(script)
            .current_dir(root)
            .status()
            .with_context(|| format!("failed to spawn bash -n for {}", script.display()))?;
        if !status.success() {
            bail!(
                "shell syntax check failed for {} with status {status}",
                script.display()
            );
        }
    }
    println!("Shell syntax check passed ({} script(s)).", scripts.len());
    Ok(())
}

fn collect_shell_scripts(dir: &Path, scripts: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir)
        .with_context(|| format!("failed to read directory {}", dir.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            collect_shell_scripts(&path, scripts)?;
        } else if file_type.is_file() && path.extension().and_then(|ext| ext.to_str()) == Some("sh")
        {
            scripts.push(path);
        }
    }
    Ok(())
}

/// Runs Clippy across all workspace targets with warnings denied.
pub fn run_clippy(root: &Path, offline: bool) -> Result<()> {
    let args = [
        "clippy",
        "--locked",
        "--workspace",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ];
    run_cmd_with_offline(root, "cargo", &args, offline)
}

/// Runs all workspace unit, integration, and doc tests.
pub fn run_workspace_tests(root: &Path, offline: bool) -> Result<()> {
    run_cmd_with_offline(root, "cargo", &["test", "--locked", "--workspace"], offline)?;
    run_cmd_with_offline(
        root,
        "cargo",
        &["test", "--locked", "--workspace", "--doc"],
        offline,
    )
}

/// Builds all workspace targets in release mode.
pub fn run_release_build(root: &Path, offline: bool) -> Result<()> {
    let args = ["build", "--locked", "--workspace", "--release"];
    run_cmd_with_offline(root, "cargo", &args, offline)
}

/// Runs live read-only registry resolution tests with linear retry backoff.
pub fn run_online_checks(root: &Path, retries: u64) -> Result<()> {
    let attempts = retries.max(1);
    let args = [
        "test",
        "--locked",
        "-p",
        "homelab-tests",
        "--test",
        "image_pinning",
        "online_",
        "--",
        "--ignored",
        "--test-threads=1",
    ];
    for attempt in 1..=attempts {
        if attempts > 1 {
            eprintln!("Online check attempt {attempt} of {attempts}");
        }
        match run_cmd(root, "cargo", &args) {
            Ok(()) => return Ok(()),
            Err(error) if attempt < attempts => {
                let delay_secs = attempt.saturating_mul(15);
                eprintln!("Online check failed ({error}); retrying in {delay_secs}s");
                thread::sleep(Duration::from_secs(delay_secs));
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Formats Rust sources and normalizes CRLF line endings when `unix2dos` is installed.
pub fn format_workspace(root: &Path) -> Result<()> {
    run_cmd(root, "cargo", &["fmt", "--all"])?;
    if Command::new("unix2dos").arg("--version").output().is_ok() {
        normalize_crlf(root)?;
    }
    Ok(())
}

fn normalize_crlf(dir: &Path) -> Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        if name == ".git" || name == "target" {
            continue;
        }
        if entry.file_type()?.is_dir() {
            normalize_crlf(&path)?;
        } else if let Some(ext) = path.extension().and_then(|e| e.to_str())
            && matches!(ext, "rs" | "toml" | "md" | "yml" | "yaml" | "json")
        {
            let _ = Command::new("unix2dos").arg("-q").arg(&path).status();
        }
    }
    Ok(())
}
