//! Digest-pinned updates, previous-digest tracking, and health rollback.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use hl_core::{PathLayout, StackConfig, UpdateMode, UpdatePolicy};
use homelab_d::clock::Clock;
use homelab_d::{
    AuditKind, DaemonContext, DaemonResult, DeployOutcome, HealthStatus, StackDeployer,
    TriggerSource,
};
use homelab_tests::TestEnv;

use crate::common::test_manifest;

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

#[derive(Debug)]
struct SwitchingDeployer {
    deploys: AtomicUsize,
    healthy: AtomicBool,
    images: std::sync::Mutex<Vec<String>>,
}

impl SwitchingDeployer {
    fn new(healthy: bool) -> Self {
        Self {
            deploys: AtomicUsize::new(0),
            healthy: AtomicBool::new(healthy),
            images: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn images(&self) -> Result<Vec<String>> {
        Ok(self
            .images
            .lock()
            .map_err(|_| anyhow::anyhow!("image log lock was poisoned"))?
            .clone())
    }
}

#[async_trait]
impl StackDeployer for SwitchingDeployer {
    async fn deploy(
        &self,
        _layout: &PathLayout,
        _stack_name: &str,
        stack: &StackConfig,
    ) -> DaemonResult<DeployOutcome> {
        let count = self.deploys.fetch_add(1, Ordering::SeqCst) + 1;
        let image = stack.image.clone().unwrap_or_default();
        let digest = image
            .split_once('@')
            .map(|(_, digest)| digest.to_owned())
            .unwrap_or_else(|| format!("sha256:{count}"));
        self.images
            .lock()
            .map_err(|_| homelab_d::DaemonError::Ipc("image log poisoned".into()))?
            .push(image.clone());
        Ok(DeployOutcome { image, digest })
    }

    async fn health(
        &self,
        _layout: &PathLayout,
        _stack_name: &str,
        _stack: &StackConfig,
    ) -> DaemonResult<HealthStatus> {
        Ok(if self.healthy.load(Ordering::SeqCst) {
            HealthStatus::healthy("running")
        } else {
            HealthStatus::unhealthy("container is restarting")
        })
    }
}

fn manifest(mode: UpdateMode) -> hl_core::Manifest {
    let mut manifest = test_manifest(true);
    if let Some(stack) = manifest.stacks.get_mut("web_app") {
        stack.update = UpdatePolicy {
            mode,
            schedule: Some("0 2 * * 1".into()),
            pre_update_backup: false,
            health_timeout_secs: 10,
        };
    }
    manifest
}

#[tokio::test]
async fn pinned_digest_update_tracks_previous_digest_and_audits() -> Result<()> {
    let env = TestEnv::new()?;
    let deployer = Arc::new(SwitchingDeployer::new(true));
    let context = DaemonContext::new(
        env.layout().clone(),
        manifest(UpdateMode::PinnedDigest),
        deployer.clone(),
    )?
    .with_clock(Arc::new(TestClock::default()));

    context
        .deploy_stack("web_app", TriggerSource::Manual)
        .await?;
    let outcome = context.update_stack("web_app", "test").await?;

    assert!(outcome.changed);
    assert!(!outcome.rolled_back);
    assert_eq!(outcome.previous_digest.as_deref(), Some("sha256:1"));
    assert_eq!(outcome.digest, "sha256:2");
    assert!(
        context
            .audit()
            .read_all()?
            .iter()
            .any(|event| event.kind == AuditKind::ImageUpdate)
    );
    Ok(())
}

#[tokio::test]
async fn unhealthy_update_rolls_back_to_previous_digest() -> Result<()> {
    let env = TestEnv::new()?;
    let deployer = Arc::new(SwitchingDeployer::new(true));
    let context = DaemonContext::new(
        env.layout().clone(),
        manifest(UpdateMode::PinnedDigest),
        deployer.clone(),
    )?
    .with_clock(Arc::new(TestClock::default()));

    context
        .deploy_stack("web_app", TriggerSource::Manual)
        .await?;
    deployer.healthy.store(false, Ordering::SeqCst);
    let outcome = context.update_stack("web_app", "test").await?;

    assert!(outcome.rolled_back);
    assert!(!outcome.changed);
    assert_eq!(outcome.digest, "sha256:1");
    let images = deployer.images()?;
    assert_eq!(images.len(), 3, "initial deploy, update, rollback");
    assert_eq!(images[2], "ghcr.io/owner/web-app@sha256:1");
    Ok(())
}

#[tokio::test]
async fn manual_mode_rejects_automatic_updates() -> Result<()> {
    let env = TestEnv::new()?;
    let context = DaemonContext::new(
        env.layout().clone(),
        manifest(UpdateMode::Manual),
        Arc::new(SwitchingDeployer::new(true)),
    )?;
    assert!(context.update_stack("web_app", "test").await.is_err());
    Ok(())
}
