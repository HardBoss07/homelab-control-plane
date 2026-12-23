//! Post-deploy health gating and automatic rollback driven by an injected clock.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use hl_core::{PathLayout, StackConfig};
use homelab_d::clock::Clock;
use homelab_d::{
    AuditKind, DaemonContext, DaemonResult, DaemonState, DeployOutcome, DeploymentRecord,
    HealthStatus, StackDeployer, TriggerSource,
};
use homelab_tests::TestEnv;

use crate::common::{RecordingDeployer, test_manifest};

#[derive(Debug, Default)]
struct TestClock {
    now: AtomicUsize,
}

#[async_trait]
impl Clock for TestClock {
    async fn sleep(&self, duration: Duration) {
        self.now
            .fetch_add(duration.as_secs() as usize, Ordering::SeqCst);
    }

    fn now_unix(&self) -> u64 {
        self.now.load(Ordering::SeqCst) as u64
    }
}

#[derive(Debug, Default)]
struct UnhealthyDeployer {
    deploys: AtomicUsize,
    images: std::sync::Mutex<Vec<String>>,
}

#[async_trait]
impl StackDeployer for UnhealthyDeployer {
    async fn deploy(
        &self,
        _layout: &PathLayout,
        _stack_name: &str,
        stack: &StackConfig,
    ) -> DaemonResult<DeployOutcome> {
        let count = self.deploys.fetch_add(1, Ordering::SeqCst) + 1;
        let image = stack.image.clone().unwrap_or_default();
        if let Ok(mut images) = self.images.lock() {
            images.push(image.clone());
        }
        Ok(DeployOutcome {
            image,
            digest: format!("sha256:deploy-{count}"),
        })
    }

    async fn health(
        &self,
        _layout: &PathLayout,
        _stack_name: &str,
        _stack: &StackConfig,
    ) -> DaemonResult<HealthStatus> {
        Ok(HealthStatus::unhealthy("container is restarting"))
    }
}

fn prior() -> DeploymentRecord {
    DeploymentRecord {
        image: "ghcr.io/owner/old:latest".to_owned(),
        digest: "sha256:old".to_owned(),
        timestamp: 1,
        trigger: TriggerSource::Manual,
    }
}

#[tokio::test]
async fn unhealthy_deploy_reverts_to_persisted_previous_digest() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut state = DaemonState::load(layout)?;
    state.save_deployment(layout, "web_app", prior())?;

    let deployer = Arc::new(UnhealthyDeployer::default());
    let context = DaemonContext::new(layout.clone(), test_manifest(true), deployer.clone())?
        .with_clock(Arc::new(TestClock::default()));

    let record = context
        .deploy_stack("web_app", TriggerSource::Manual)
        .await?;

    assert_eq!(record.trigger, TriggerSource::Rollback);
    assert_eq!(record.image, "ghcr.io/owner/old@sha256:old");
    let images = deployer
        .images
        .lock()
        .map_err(|_| anyhow::anyhow!("image log lock was poisoned"))?
        .clone();
    assert_eq!(images.len(), 2, "deploy then revert");
    assert_eq!(images[1], "ghcr.io/owner/old@sha256:old");

    let reloaded = DaemonState::load(layout)?;
    assert!(reloaded.rollback_target("web_app").is_none());
    let audit = context.audit().read_all()?;
    assert!(
        audit
            .iter()
            .any(|event| event.kind == AuditKind::AutoRollback)
    );
    assert!(audit.iter().any(|event| event.detail.contains("reverted")));
    Ok(())
}

#[tokio::test]
async fn rollback_without_target_leaves_live_compose_untouched() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let manifest = test_manifest(true);
    std::fs::write(layout.manifest_path(), manifest.to_toml_string()?)?;
    let compose = hl_docker::standalone_file_path(layout, "web_app");
    if let Some(parent) = compose.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let previous = homelab_d::health::previous_path(&compose);
    std::fs::write(&compose, "services: live\n")?;
    std::fs::write(&previous, "services: stale\n")?;

    let context = DaemonContext::new(
        layout.clone(),
        manifest,
        Arc::new(RecordingDeployer::default()),
    )?;
    let outcome = context.rollback_stack("web_app", "web", true).await;
    assert!(
        outcome.is_err(),
        "a stack with no prior deployment must fail rollback"
    );
    assert_eq!(
        std::fs::read_to_string(&compose)?,
        "services: live\n",
        "failed rollback must not rewrite the live Compose file"
    );
    Ok(())
}

#[tokio::test]
async fn rollback_checkout_failure_leaves_live_compose_untouched() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut manifest = test_manifest(false);
    let stack = manifest
        .stacks
        .get_mut("web_app")
        .ok_or_else(|| anyhow::anyhow!("web_app stack missing from test manifest"))?;
    stack.build_mode = hl_core::BuildMode::Local;
    std::fs::write(layout.manifest_path(), manifest.to_toml_string()?)?;
    let compose = hl_docker::standalone_file_path(layout, "web_app");
    if let Some(parent) = compose.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let previous = homelab_d::health::previous_path(&compose);
    std::fs::write(&compose, "services: live\n")?;
    std::fs::write(&previous, "services: stale\n")?;
    std::fs::create_dir_all(layout.stack_source_dir("web_app"))?;

    let mut state = DaemonState::load(layout)?;
    state.save_deployment(
        layout,
        "web_app",
        DeploymentRecord {
            image: "local/web_app".to_owned(),
            digest: "main branch".to_owned(),
            timestamp: 1,
            trigger: TriggerSource::Manual,
        },
    )?;
    state.save_deployment(
        layout,
        "web_app",
        DeploymentRecord {
            image: "local/web_app".to_owned(),
            digest: "latest-build".to_owned(),
            timestamp: 2,
            trigger: TriggerSource::Manual,
        },
    )?;

    let context = DaemonContext::new(
        layout.clone(),
        manifest,
        Arc::new(RecordingDeployer::default()),
    )?;
    let outcome = context.rollback_stack("web_app", "web", true).await;
    assert!(
        outcome.is_err(),
        "an invalid recorded commit must fail rollback during pinning"
    );
    assert_eq!(
        std::fs::read_to_string(&compose)?,
        "services: live\n",
        "a failed rollback must not restore .previous over the live Compose file"
    );
    assert_eq!(std::fs::read_to_string(&previous)?, "services: stale\n");
    Ok(())
}

#[tokio::test]
async fn healthy_deploy_clears_rollback_target_without_reverting() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let deployer = Arc::new(RecordingDeployer::default());
    let context = DaemonContext::new(layout.clone(), test_manifest(true), deployer.clone())?;

    context
        .deploy_stack("web_app", TriggerSource::Manual)
        .await?;
    context
        .deploy_stack("web_app", TriggerSource::Manual)
        .await?;

    let state = DaemonState::load(layout)?;
    assert_eq!(state.history("web_app").len(), 2);
    assert!(state.rollback_target("web_app").is_none());
    assert_eq!(deployer.calls.load(Ordering::SeqCst), 2);
    assert!(
        !context
            .audit()
            .read_all()?
            .iter()
            .any(|event| event.kind == AuditKind::AutoRollback)
    );
    Ok(())
}
