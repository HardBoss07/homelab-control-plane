//! Git fast-forward synchronization for locally built stacks.

use std::path::Path;

use hl_core::{PathLayout, SHALLOW_CLONE_DEPTH};

use crate::error::{DaemonError, DaemonResult};

/// Fast-forwards `sources/<stack>/` and returns the resulting commit hash.
pub async fn fast_forward(
    layout: &PathLayout,
    stack_name: &str,
    branch: Option<&str>,
) -> DaemonResult<String> {
    let directory = layout.stack_source_dir(stack_name);
    if !directory.is_dir() {
        return Err(DaemonError::Git(format!(
            "source directory {} does not exist",
            directory.display()
        )));
    }

    match branch {
        Some(branch) if !branch.is_empty() => {
            run_git(
                &directory,
                &["fetch", "--depth", SHALLOW_CLONE_DEPTH, "origin", branch],
            )
            .await?;
            run_git(&directory, &["checkout", "-B", branch, "FETCH_HEAD"]).await?;
        }
        _ => {
            run_git(&directory, &["pull", "--ff-only"]).await?;
        }
    }

    let commit = run_git(&directory, &["rev-parse", "HEAD"]).await?;
    Ok(commit.trim().to_owned())
}

/// Checks out an exact commit so a local-build rollback rebuilds prior code.
pub async fn checkout(layout: &PathLayout, stack_name: &str, commit: &str) -> DaemonResult<()> {
    let directory = layout.stack_source_dir(stack_name);
    if !directory.is_dir() {
        return Err(DaemonError::Git(format!(
            "source directory {} does not exist",
            directory.display()
        )));
    }
    if commit.trim().is_empty() {
        return Err(DaemonError::Git(
            "local rollback requires a recorded commit".into(),
        ));
    }
    run_git(&directory, &["checkout", "--force", commit]).await?;
    Ok(())
}

async fn run_git(directory: &Path, args: &[&str]) -> DaemonResult<String> {
    let output = tokio::process::Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .output()
        .await
        .map_err(|source| DaemonError::Git(format!("failed to spawn git: {source}")))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(DaemonError::Git(format!(
            "git {} failed: {}",
            args.join(" "),
            stderr.trim()
        )));
    }

    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}
