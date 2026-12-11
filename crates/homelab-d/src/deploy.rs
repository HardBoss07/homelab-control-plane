//! Stack deployment abstraction and the Docker Compose implementation.

use async_trait::async_trait;
use hl_core::{BuildMode, PathLayout, StackConfig};
use hl_docker::{
    ComposeAction, ComposeInvocation, ComposeStrategy, choose_strategy, invocation_for_stack,
    run_compose, write_stack_compose,
};

use crate::error::{DaemonError, DaemonResult};
use crate::git_sync;
use crate::health::HealthStatus;
use crate::state::DeploymentRecord;

/// Image reference and digest produced by a deployment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeployOutcome {
    pub image: String,
    pub digest: String,
}

/// Executes a stack deployment. Tests substitute an in-memory implementation.
#[async_trait]
pub trait StackDeployer: Send + Sync + std::fmt::Debug {
    async fn deploy(
        &self,
        layout: &PathLayout,
        stack_name: &str,
        stack: &StackConfig,
    ) -> DaemonResult<DeployOutcome>;

    /// Reports container health for the post-deploy gate.
    ///
    /// The default verdict is healthy so in-memory test deployers stay simple.
    async fn health(
        &self,
        _layout: &PathLayout,
        _stack_name: &str,
        _stack: &StackConfig,
    ) -> DaemonResult<HealthStatus> {
        Ok(HealthStatus::healthy("no health probe configured"))
    }
}

/// Deploys stacks through `docker compose` and optional Git fast-forwards.
#[derive(Debug, Default, Clone, Copy)]
pub struct DockerDeployer;

#[async_trait]
impl StackDeployer for DockerDeployer {
    async fn deploy(
        &self,
        layout: &PathLayout,
        stack_name: &str,
        stack: &StackConfig,
    ) -> DaemonResult<DeployOutcome> {
        if matches!(stack.build_mode, BuildMode::Local) {
            let commit =
                git_sync::fast_forward(layout, stack_name, stack.branch.as_deref()).await?;
            write_stack_compose(layout, stack_name, stack)?;
            let invocation = resolve_invocation(layout, stack_name, stack);
            run_compose(&invocation, ComposeAction::Build).await?;
            run_compose(&invocation, ComposeAction::Up).await?;
            let image = stack.image.clone().unwrap_or_else(|| stack_name.to_owned());
            return Ok(DeployOutcome {
                image,
                digest: commit,
            });
        }

        write_stack_compose(layout, stack_name, stack)?;
        let invocation = resolve_invocation(layout, stack_name, stack);
        run_compose(&invocation, ComposeAction::Pull).await?;
        run_compose(&invocation, ComposeAction::Up).await?;

        let outcome = match stack.image.clone() {
            Some(image) => {
                let digest = image_digest(&image).await;
                DeployOutcome { image, digest }
            }
            None => resolve_container(&invocation, stack_name).await,
        };
        Ok(outcome)
    }

    async fn health(
        &self,
        layout: &PathLayout,
        stack_name: &str,
        stack: &StackConfig,
    ) -> DaemonResult<HealthStatus> {
        crate::health::docker_health(layout, stack_name, stack).await
    }
}

/// Pins an image reference to a stored digest so a rollback runs the prior image.
#[must_use]
pub(crate) fn pinned_image(record: &DeploymentRecord) -> String {
    let digest = record.digest.trim();
    if digest.starts_with("sha256:") {
        let repository = record.image.split('@').next().unwrap_or(&record.image);
        let repository = match repository.rsplit_once(':') {
            Some((head, tail)) if !tail.contains('/') => head,
            _ => repository,
        };
        return format!("{repository}@{digest}");
    }
    record.image.clone()
}

pub(crate) fn resolve_invocation(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
) -> ComposeInvocation {
    let standalone = matches!(
        choose_strategy(layout, stack_name, stack),
        ComposeStrategy::Standalone
    );
    invocation_for_stack(layout, stack_name, standalone)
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

async fn resolve_container(invocation: &ComposeInvocation, fallback: &str) -> DeployOutcome {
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
            digest: if digest.is_empty() {
                image.to_owned()
            } else {
                digest.to_owned()
            },
        },
        _ => fallback_outcome(),
    }
}

async fn image_digest(image: &str) -> String {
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
            let digest = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if digest.is_empty() {
                image.to_owned()
            } else {
                digest
            }
        }
        Ok(_) => image.to_owned(),
        Err(_) => image.to_owned(),
    }
}

/// Fails when a stack is not configured for automatic deployment.
pub fn ensure_auto_deploy(stack_name: &str, stack: &StackConfig) -> DaemonResult<()> {
    if stack.auto_deploy {
        Ok(())
    } else {
        Err(DaemonError::Ipc(format!(
            "stack '{stack_name}' is not configured for automatic deployment"
        )))
    }
}
