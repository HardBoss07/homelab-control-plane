//! Shared fixtures and isolated environment helpers for the centralized test suite.

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};
use hl_core::PathLayout;
use tempfile::TempDir;

/// Ephemeral homelab directory tree backed by an OS temp directory.
#[derive(Debug)]
pub struct TestEnv {
    _temp_dir: TempDir,
    layout: PathLayout,
}

impl TestEnv {
    /// Creates an isolated root directory and initializes base control-plane folders.
    pub fn new() -> Result<Self> {
        let temp_dir = TempDir::new().context("failed to create temporary test directory")?;
        let run_dir = temp_dir.path().join("run/env");
        let layout = PathLayout::new(temp_dir.path()).with_runtime_env_root(&run_dir);
        layout
            .ensure_base_dirs()
            .context("failed to initialize base PathLayout directories")?;
        Ok(Self {
            _temp_dir: temp_dir,
            layout,
        })
    }

    /// Returns the `PathLayout` rooted at the temporary directory.
    #[must_use]
    pub fn layout(&self) -> &PathLayout {
        &self.layout
    }
}

/// Initializes a temporary git repository with local identity and signing disabled.
pub fn init_git_repo(directory: &Path) -> Result<()> {
    std::fs::create_dir_all(directory)?;
    run_git(directory, &["init", "--quiet"])?;
    run_git(directory, &["config", "user.name", "Homelab Test"])?;
    run_git(directory, &["config", "user.email", "test@example.invalid"])?;
    run_git(directory, &["config", "commit.gpgsign", "false"])?;
    Ok(())
}

/// Commits `file` with `contents` and returns the full commit object id.
pub fn git_commit(directory: &Path, file: &str, contents: &str, message: &str) -> Result<String> {
    std::fs::write(directory.join(file), contents)?;
    run_git(directory, &["add", file])?;
    run_git(
        directory,
        &["commit", "--quiet", "--no-gpg-sign", "-m", message],
    )?;
    git_head(directory)
}

/// Returns the commit object id currently checked out at `HEAD`.
pub fn git_head(directory: &Path) -> Result<String> {
    run_git(directory, &["rev-parse", "HEAD"])
}

/// Returns true when `HEAD` is detached instead of attached to a branch.
pub fn git_head_is_detached(directory: &Path) -> Result<bool> {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(["symbolic-ref", "--quiet", "HEAD"])
        .output()?;
    Ok(!output.status.success())
}

fn run_git(directory: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .output()?;
    if !output.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

pub fn strip_ansi(text: &str) -> String {
    let mut result = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' && chars.peek() == Some(&'[') {
            chars.next();
            for next in chars.by_ref() {
                if next.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            result.push(ch);
        }
    }
    result
}
