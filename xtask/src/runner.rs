use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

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
    let status = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .status()
        .with_context(|| format!("failed to spawn `{program}`"))?;

    if !status.success() {
        bail!(
            "command `{program} {}` exited with status {status}",
            args.join(" ")
        );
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
        bail!("script `{script}` exited with status {status}");
    }
    Ok(())
}

/// Runs `cargo deny check`, or reports a skip when the subcommand is absent.
pub fn check_dependencies(root: &Path) -> Result<()> {
    if !cargo_subcommand_available("deny") {
        eprintln!("cargo-deny is not installed; skipping dependency policy check");
        return Ok(());
    }
    run_cmd(root, "cargo", &["deny", "check"])
}

fn cargo_subcommand_available(subcommand: &str) -> bool {
    Command::new("cargo")
        .args([subcommand, "--version"])
        .output()
        .is_ok_and(|output| output.status.success())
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
