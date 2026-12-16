//! Docker Compose process helpers used by the deployer.

use hl_core::{PathLayout, StackConfig};
use hl_docker::{ComposeAction, ComposeInvocation, run_compose, write_stack_compose};

use super::{DeployOutcome, normalize_digest, resolve_invocation};
use crate::error::{DaemonError, DaemonResult};
use crate::git_sync;

pub(super) async fn deploy_local(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
    commit: Option<&str>,
) -> DaemonResult<DeployOutcome> {
    let commit = match commit {
        Some(commit) => {
            git_sync::checkout(layout, stack_name, commit).await?;
            commit.to_owned()
        }
        None => git_sync::fast_forward(layout, stack_name, stack.branch.as_deref()).await?,
    };
    layout.ensure_stack_volume_dirs(stack_name, &stack.volumes)?;
    write_stack_compose(layout, stack_name, stack)?;
    let invocation = resolve_invocation(layout, stack_name, stack);
    run_compose(&invocation, ComposeAction::Build).await?;
    run_compose(&invocation, ComposeAction::Up).await?;
    hl_secrets::remove_stack_env(layout, stack_name)?;
    let image = stack.image.clone().unwrap_or_else(|| stack_name.to_owned());
    Ok(DeployOutcome {
        image,
        digest: commit,
    })
}

fn compose_args(invocation: &ComposeInvocation, tail: &[&str]) -> Vec<String> {
    let mut args = vec![
        "compose".to_owned(),
        "--project-name".to_owned(),
        invocation.project.clone(),
    ];
    for file in &invocation.files {
        args.push("-f".to_owned());
        args.push(file.display().to_string());
    }
    if let Some(env_file) = &invocation.env_file {
        args.push("--env-file".to_owned());
        args.push(env_file.display().to_string());
    }
    args.extend(tail.iter().map(|arg| (*arg).to_owned()));
    args
}

async fn compose_container_id(invocation: &ComposeInvocation) -> Option<String> {
    let args = compose_args(invocation, &["ps", "-q"]);
    let output = tokio::process::Command::new("docker")
        .args(&args)
        .current_dir(&invocation.workdir)
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

pub(super) async fn resolve_container(
    invocation: &ComposeInvocation,
    fallback: &str,
) -> DeployOutcome {
    let fallback_outcome = || DeployOutcome {
        image: fallback.to_owned(),
        digest: fallback.to_owned(),
    };
    let Some(container) = compose_container_id(invocation).await else {
        return fallback_outcome();
    };
    let format = "{{.Config.Image}}|{{if .RepoDigests}}{{index .RepoDigests 0}}{{end}}";
    let output = tokio::process::Command::new("docker")
        .args(["inspect", "--format", format, &container])
        .output()
        .await;
    let text = match output {
        Ok(output) if output.status.success() => {
            String::from_utf8_lossy(&output.stdout).trim().to_owned()
        }
        _ => return fallback_outcome(),
    };
    match text.split_once('|') {
        Some((image, digest)) if !image.is_empty() => DeployOutcome {
            image: image.to_owned(),
            digest: normalize_digest(digest).unwrap_or_else(|| image.to_owned()),
        },
        _ => fallback_outcome(),
    }
}

pub(super) async fn image_digest(image: &str) -> DaemonResult<String> {
    let output = tokio::process::Command::new("docker")
        .args([
            "image",
            "inspect",
            "--format",
            "{{if .RepoDigests}}{{index .RepoDigests 0}}{{end}}",
            image,
        ])
        .output()
        .await;

    match output {
        Ok(output) if output.status.success() => {
            let raw = String::from_utf8_lossy(&output.stdout);
            normalize_digest(&raw).ok_or_else(|| {
                DaemonError::Ipc(format!(
                    "docker image inspect for '{image}' returned no sha256 digest"
                ))
            })
        }
        Ok(output) => Err(DaemonError::Ipc(format!(
            "docker image inspect for '{image}' failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))),
        Err(source) => Err(DaemonError::Ipc(format!(
            "docker image inspect for '{image}' could not run: {source}"
        ))),
    }
}
