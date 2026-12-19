use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::{Result, anyhow};
use hl_secrets::{VaultData, materialize_stack_env};
use homelab_d::{DaemonContext, DaemonError, DaemonResult, TriggerSource};
use homelab_tests::TestEnv;

use crate::common::{EnvProbeDeployer, RecordingDeployer, test_manifest};

#[tokio::test]
async fn deploy_materializes_scoped_env_from_vault_before_deploying() -> Result<()> {
    let env = TestEnv::new()?;
    let mut vault = VaultData::new();
    vault.set_stack_secret("web_app", "DATABASE_URL", "postgres://user:pass@db/app");
    vault.set_stack_secret("web_app", "UNUSED_SECRET", "must-not-appear");

    let mut manifest = test_manifest(true);
    let stack = manifest
        .stacks
        .get_mut("web_app")
        .ok_or_else(|| anyhow!("manifest does not define web_app"))?;
    stack.secrets = vec!["DATABASE_URL".to_owned(), "MISSING_KEY".to_owned()];

    let deployer = Arc::new(EnvProbeDeployer::default());
    let context = Arc::new(
        DaemonContext::new(env.layout().clone(), manifest, deployer.clone())?.with_vault(vault),
    );

    context
        .deploy_stack("web_app", TriggerSource::Manual)
        .await?;

    let observed = deployer
        .observed
        .lock()
        .map_err(|_| anyhow!("env probe lock was poisoned"))?
        .clone()
        .ok_or_else(|| anyhow!("deployer did not observe runtime env for web_app"))?;
    assert_eq!(observed, "DATABASE_URL=postgres://user:pass@db/app\n");

    let env_path = env.layout().runtime_env_dir().join("web_app.env");
    assert!(
        !env_path.exists(),
        "the deploy guard must unlink the scoped .env when deploy_stack returns"
    );

    #[cfg(unix)]
    {
        let mode = deployer
            .observed_mode
            .lock()
            .map_err(|_| anyhow!("env mode probe lock was poisoned"))?
            .ok_or_else(|| anyhow!("deployer did not observe the runtime env mode"))?;
        assert_eq!(
            mode, 0o600,
            "the materialized scoped .env must stay private"
        );
    }
    Ok(())
}

#[tokio::test]
async fn deploy_uses_manifest_reloaded_from_disk() -> Result<()> {
    let env = TestEnv::new()?;
    let deployer = Arc::new(RecordingDeployer::default());

    let mut initial = test_manifest(true);
    let stack = initial
        .stacks
        .get_mut("web_app")
        .ok_or_else(|| anyhow!("manifest does not define web_app"))?;
    stack.image = Some("ghcr.io/owner/old:latest".to_owned());

    let context = Arc::new(DaemonContext::new(
        env.layout().clone(),
        initial,
        deployer.clone(),
    )?);

    let mut updated = test_manifest(true);
    let stack = updated
        .stacks
        .get_mut("web_app")
        .ok_or_else(|| anyhow!("manifest does not define web_app"))?;
    stack.image = Some("ghcr.io/owner/new:latest".to_owned());
    std::fs::write(env.layout().manifest_path(), updated.to_toml_string()?)?;

    let record = context
        .deploy_stack("web_app", TriggerSource::Manual)
        .await?;
    assert_eq!(record.image, "ghcr.io/owner/new:latest");
    assert_eq!(deployer.calls.load(Ordering::SeqCst), 1);
    Ok(())
}

#[test]
fn failed_compose_unlinks_scoped_env_and_keeps_primary_error() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();

    let vault = VaultData::new();
    let env_path = materialize_stack_env(layout, "web_app", &vault, &[])?;
    assert!(
        env_path.is_file(),
        "the scoped .env must exist before deploy"
    );

    let compose: DaemonResult<()> = Err(DaemonError::Ipc("compose up failed".to_owned()));
    let outcome = homelab_d::deploy::unlink_stack_env_after_compose(compose, layout, "web_app");

    assert!(
        outcome.is_err(),
        "the primary compose error must be preserved"
    );
    assert!(
        !env_path.exists(),
        "a failed compose run must still unlink the scoped .env"
    );
    Ok(())
}
