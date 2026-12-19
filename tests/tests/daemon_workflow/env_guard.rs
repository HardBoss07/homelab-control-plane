//! F-04 regression coverage: the deploy guard unlinks the scoped `.env` on
//! every error path and on cancellation, not only after a compose run.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, anyhow};
use async_trait::async_trait;
use hl_core::{Manifest, PathLayout, StackConfig};
use hl_secrets::VaultData;
use homelab_d::{
    DaemonContext, DaemonError, DaemonResult, DeployOutcome, StackDeployer, TriggerSource,
};
use homelab_tests::TestEnv;

use crate::common::test_manifest;

/// A deployer whose compose step always fails.
#[derive(Debug, Default)]
struct FailingDeployer;

#[async_trait]
impl StackDeployer for FailingDeployer {
    async fn deploy(
        &self,
        _layout: &PathLayout,
        stack_name: &str,
        _stack: &StackConfig,
    ) -> DaemonResult<DeployOutcome> {
        Err(DaemonError::Ipc(format!(
            "compose up failed for {stack_name}"
        )))
    }
}

/// A deployer that blocks until the deploy future is dropped or cancelled.
#[derive(Debug, Default)]
struct HangingDeployer;

#[async_trait]
impl StackDeployer for HangingDeployer {
    async fn deploy(
        &self,
        _layout: &PathLayout,
        _stack_name: &str,
        _stack: &StackConfig,
    ) -> DaemonResult<DeployOutcome> {
        tokio::time::sleep(Duration::from_secs(60)).await;
        Ok(DeployOutcome {
            image: "local/web_app".to_owned(),
            digest: "digest-web_app".to_owned(),
        })
    }
}

fn guarded_manifest_and_vault() -> Result<(Manifest, VaultData)> {
    let mut manifest = test_manifest(true);
    let stack = manifest
        .stacks
        .get_mut("web_app")
        .ok_or_else(|| anyhow!("manifest does not define web_app"))?;
    stack.secrets = vec!["DATABASE_URL".to_owned()];

    let mut vault = VaultData::new();
    vault.set_stack_secret("web_app", "DATABASE_URL", "postgres://user:pass@db/app");
    Ok((manifest, vault))
}

#[tokio::test]
async fn failed_deploy_unlinks_scoped_env() -> Result<()> {
    let env = TestEnv::new()?;
    let (manifest, vault) = guarded_manifest_and_vault()?;

    let context = DaemonContext::new(env.layout().clone(), manifest, Arc::new(FailingDeployer))?
        .with_vault(vault);

    let outcome = context.deploy_stack("web_app", TriggerSource::Manual).await;
    assert!(outcome.is_err(), "a failed deploy must report an error");

    let env_path = env.layout().runtime_env_dir().join("web_app.env");
    assert!(
        !env_path.exists(),
        "a failed deploy must unlink the scoped .env via the guard"
    );
    Ok(())
}

#[tokio::test]
async fn cancelled_deploy_unlinks_scoped_env() -> Result<()> {
    let env = TestEnv::new()?;
    let (manifest, vault) = guarded_manifest_and_vault()?;

    let context = DaemonContext::new(env.layout().clone(), manifest, Arc::new(HangingDeployer))?
        .with_vault(vault);

    let outcome = tokio::time::timeout(
        Duration::from_secs(1),
        context.deploy_stack("web_app", TriggerSource::Manual),
    )
    .await;
    assert!(
        outcome.is_err(),
        "the deploy future must be cancelled while compose is pending"
    );

    let env_path = env.layout().runtime_env_dir().join("web_app.env");
    assert!(
        !env_path.exists(),
        "cancellation must unlink the scoped .env via the guard"
    );
    Ok(())
}
