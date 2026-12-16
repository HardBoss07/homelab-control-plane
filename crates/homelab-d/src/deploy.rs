//! Stack deployment abstraction and the Docker Compose implementation.

use async_trait::async_trait;
use hl_core::{BuildMode, PathLayout, StackConfig};
use hl_docker::{
    ComposeAction, ComposeInvocation, ComposeStrategy, choose_strategy, invocation_for_stack,
    run_compose, write_stack_compose,
};

use crate::error::{DaemonError, DaemonResult};
use crate::health::HealthStatus;
use crate::state::DeploymentRecord;

mod docker;
use docker::{deploy_local, image_digest, resolve_container};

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

    /// Applies the exact commit stored for a local-build rollback, then deploys.
    ///
    /// The default forwards to `deploy` so in-memory test deployers stay simple.
    async fn deploy_commit(
        &self,
        layout: &PathLayout,
        stack_name: &str,
        stack: &StackConfig,
        _commit: &str,
    ) -> DaemonResult<DeployOutcome> {
        self.deploy(layout, stack_name, stack).await
    }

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

    /// Stops a stack before data restore. The default is a no-op for tests.
    async fn stop(
        &self,
        _layout: &PathLayout,
        _stack_name: &str,
        _stack: &StackConfig,
    ) -> DaemonResult<()> {
        Ok(())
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
            return deploy_local(layout, stack_name, stack, None).await;
        }

        layout.ensure_stack_volume_dirs(stack_name, &stack.volumes)?;
        write_stack_compose(layout, stack_name, stack)?;
        let invocation = resolve_invocation(layout, stack_name, stack);
        run_compose(&invocation, ComposeAction::Pull).await?;
        run_compose(&invocation, ComposeAction::Up).await?;
        hl_secrets::remove_stack_env(layout, stack_name)?;

        let outcome = match stack.image.clone() {
            Some(image) => {
                let digest = image_digest(&image).await?;
                DeployOutcome { image, digest }
            }
            None => resolve_container(&invocation, stack_name).await,
        };
        Ok(outcome)
    }

    async fn deploy_commit(
        &self,
        layout: &PathLayout,
        stack_name: &str,
        stack: &StackConfig,
        commit: &str,
    ) -> DaemonResult<DeployOutcome> {
        if matches!(stack.build_mode, BuildMode::Local) {
            return deploy_local(layout, stack_name, stack, Some(commit)).await;
        }
        self.deploy(layout, stack_name, stack).await
    }

    async fn health(
        &self,
        layout: &PathLayout,
        stack_name: &str,
        stack: &StackConfig,
    ) -> DaemonResult<HealthStatus> {
        crate::health::docker_health(layout, stack_name, stack).await
    }

    async fn stop(
        &self,
        layout: &PathLayout,
        stack_name: &str,
        stack: &StackConfig,
    ) -> DaemonResult<()> {
        let invocation = resolve_invocation(layout, stack_name, stack);
        run_compose(&invocation, ComposeAction::Down).await?;
        Ok(())
    }
}

/// Pins an image reference to a stored digest so a rollback runs the prior image.
///
/// Accepts both `sha256:...` and `repo@sha256:...` digest formats.
#[must_use]
pub fn pinned_image(record: &DeploymentRecord) -> String {
    let Some(digest) = normalize_digest(&record.digest) else {
        return record.image.clone();
    };
    let repository = record.image.split('@').next().unwrap_or(&record.image);
    let repository = match repository.rsplit_once(':') {
        Some((head, tail)) if !tail.contains('/') => head,
        _ => repository,
    };
    format!("{repository}@{digest}")
}

/// Extracts a normalized `sha256:...` digest from `repo@sha256:...` or bare input.
pub(crate) fn normalize_digest(value: &str) -> Option<String> {
    let value = value.trim();
    let digest = value.rsplit('@').next().unwrap_or(value);
    digest.starts_with("sha256:").then(|| digest.to_owned())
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
