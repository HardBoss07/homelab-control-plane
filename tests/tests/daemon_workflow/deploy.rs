use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::{Result, anyhow};
use hl_secrets::VaultData;
use homelab_d::{DaemonContext, TriggerSource};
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
        .ok_or_else(|| anyhow!("deployer did not observe runtime/stacks/web_app/.env"))?;
    assert_eq!(observed, "DATABASE_URL=postgres://user:pass@db/app\n");

    let env_path = env.layout().runtime_stack_dir("web_app").join(".env");
    assert_eq!(std::fs::read_to_string(env_path)?.as_str(), observed);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(env.layout().runtime_stack_dir("web_app").join(".env"))?
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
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
