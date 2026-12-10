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
