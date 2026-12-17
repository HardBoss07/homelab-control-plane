//! Restic credential lookup reports missing vault keys instead of a silent `None`.

use std::sync::Arc;

use anyhow::Result;
use hl_core::{BackupConfig, Manifest};
use hl_secrets::VaultData;
use homelab_d::{DaemonContext, DaemonError};
use homelab_tests::TestEnv;

use crate::common::{RecordingDeployer, test_manifest};

fn with_enabled_backup(mut manifest: Manifest) -> Manifest {
    manifest.backup = Some(BackupConfig {
        enabled: true,
        repository_key: "RESTIC_REPOSITORY".to_owned(),
        password_key: "RESTIC_PASSWORD".to_owned(),
        schedule: "0 3 * * *".to_owned(),
        keep_daily: 7,
        keep_weekly: 5,
        keep_monthly: 12,
    });
    manifest
}

fn context(env: &TestEnv, manifest: Manifest, vault: VaultData) -> Result<DaemonContext> {
    Ok(DaemonContext::new(
        env.layout().clone(),
        manifest,
        Arc::new(RecordingDeployer::default()),
    )?
    .with_vault(vault))
}

#[tokio::test]
async fn missing_vault_keys_return_named_backup_error() -> Result<()> {
    let env = TestEnv::new()?;
    let context = context(
        &env,
        with_enabled_backup(test_manifest(true)),
        VaultData::new(),
    )?;

    match context.backup_credentials_now().await {
        Err(DaemonError::Backup(hl_backup::BackupError::MissingCredential(detail))) => {
            assert!(
                detail.contains("RESTIC_REPOSITORY"),
                "the error must name the missing key: {detail}"
            );
        }
        other => anyhow::bail!("expected a named missing-credential error, got {other:?}"),
    }
    Ok(())
}

#[tokio::test]
async fn disabled_backup_policy_returns_none() -> Result<()> {
    let env = TestEnv::new()?;
    let context = context(&env, test_manifest(true), VaultData::new())?;

    assert!(
        context.backup_credentials_now().await?.is_none(),
        "a disabled backup policy must not request credentials"
    );
    Ok(())
}
