//! JavaScript syntax and node:test checks for repository web assets.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, bail};

use crate::error::CommandFailed;

const SKIP_DIRS: [&str; 2] = ["node_modules", "target"];

/// Runs syntax checks for every .js/.mjs file, then the JS test suite.
pub fn run_js(root: &Path) -> Result<()> {
    check_js(root)?;
    test_js(root)
}

/// Recursively checks every .js and .mjs file with `node --check`.
pub fn check_js(root: &Path) -> Result<()> {
    let mut files = Vec::new();
    collect_js_files(root, &mut files)?;
    files.sort();
    let mut failed = Vec::new();
    for path in &files {
        let status = Command::new("node")
            .arg("--check")
            .arg(path)
            .current_dir(root)
            .status()
            .with_context(|| format!("failed to spawn node --check for {}", path.display()))?;
        if !status.success() {
            eprintln!("JavaScript syntax check failed: {}", path.display());
            failed.push(path.display().to_string());
        }
    }
    if !failed.is_empty() {
        bail!(
            "JavaScript syntax check failed for {} file(s): {}",
            failed.len(),
            failed.join(", ")
        );
    }
    println!("JavaScript syntax check passed ({} file(s)).", files.len());
    Ok(())
}

fn collect_js_files(dir: &Path, files: &mut Vec<PathBuf>) -> Result<()> {
    for entry in std::fs::read_dir(dir)
        .with_context(|| format!("failed to read directory {}", dir.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            if entry
                .file_name()
                .to_str()
                .is_some_and(|name| SKIP_DIRS.contains(&name))
            {
                continue;
            }
            collect_js_files(&path, files)?;
        } else if file_type.is_file()
            && matches!(
                path.extension().and_then(|ext| ext.to_str()),
                Some("js" | "mjs")
            )
        {
            files.push(path);
        }
    }
    Ok(())
}

/// Runs `node --test` over sorted tests/js/*.test.mjs files.
pub fn test_js(root: &Path) -> Result<()> {
    let test_dir = root.join("tests").join("js");
    let mut tests = Vec::new();
    if test_dir.is_dir() {
        for entry in std::fs::read_dir(&test_dir)
            .with_context(|| format!("failed to read directory {}", test_dir.display()))?
        {
            let entry = entry?;
            let path = entry.path();
            let is_file = entry.file_type()?.is_file();
            let is_test = entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.ends_with(".test.mjs"));
            if is_file && is_test {
                tests.push(path);
            }
        }
    }
    tests.sort();
    if tests.is_empty() {
        bail!("no JavaScript test files found under tests/js/*.test.mjs");
    }
    let status = Command::new("node")
        .arg("--test")
        .args(&tests)
        .current_dir(root)
        .status()
        .context("failed to spawn node --test")?;
    if !status.success() {
        return Err(CommandFailed::new(
            format!("node --test exited with status {status}"),
            status.code(),
        )
        .into());
    }
    println!("JavaScript tests passed ({} test file(s)).", tests.len());
    Ok(())
}
