//! Materialization cleanup: a partial failure must unlink the scoped `.env`
//! files of stacks that already materialized before the failure.

use anyhow::{Context, Result};
use hl_backup::{BackupCredentials, bootstrap_restore, materialize_runtime};
use hl_secrets::VaultData;
use homelab_tests::TestEnv;

use crate::fixtures::{AlwaysSuccessRunner, FailOnDbBootstrapper, manifest};

#[test]
fn partial_materialize_failure_unlinks_completed_envs() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();

    let mut vault = VaultData::new();
    vault.set_stack_secret("app", "PRESENT_KEY", "partial-secret");
    vault.set_stack_secret("db", "POSTGRES_PASSWORD", "db-secret");

    let mut manifest = manifest();
    // BTreeMap order is alphabetical, so app materializes before db. The
    // declared ABSENT_DB_KEY makes the db step fail after app succeeded.
    let stack = manifest
        .stacks
        .get_mut("app")
        .context("manifest does not define app")?;
    stack.secrets = vec!["PRESENT_KEY".to_owned()];
    let stack = manifest
        .stacks
        .get_mut("db")
        .context("manifest does not define db")?;
    stack.secrets = vec!["POSTGRES_PASSWORD".to_owned(), "ABSENT_DB_KEY".to_owned()];

    let credentials = BackupCredentials::new("file:///tmp/repo", "password")?;
    // The bootstrapper is never reached because materialization fails first.
    let outcome = bootstrap_restore(
        layout,
        &manifest,
        &vault,
        &credentials,
        &AlwaysSuccessRunner,
        &FailOnDbBootstrapper,
        Some("latest"),
    );
    assert!(
        outcome.is_err(),
        "a missing secret key must fail the restore"
    );

    assert!(
        !layout.runtime_env_dir().join("app.env").exists(),
        "a partial materialize must unlink the already completed app .env"
    );
    assert!(
        !layout.runtime_env_dir().join("db.env").exists(),
        "the failed db .env must not remain"
    );
    Ok(())
}

#[test]
fn materialize_runtime_partial_failure_unlinks_completed_envs() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();

    let mut vault = VaultData::new();
    vault.set_stack_secret("app", "PRESENT_KEY", "partial-secret");
    vault.set_stack_secret("db", "POSTGRES_PASSWORD", "db-secret");

    let mut manifest = manifest();
    // BTreeMap order is alphabetical, so app materializes before db. The
    // declared ABSENT_DB_KEY makes the db step fail after app succeeded.
    let stack = manifest
        .stacks
        .get_mut("app")
        .context("manifest does not define app")?;
    stack.secrets = vec!["PRESENT_KEY".to_owned()];
    let stack = manifest
        .stacks
        .get_mut("db")
        .context("manifest does not define db")?;
    stack.secrets = vec!["POSTGRES_PASSWORD".to_owned(), "ABSENT_DB_KEY".to_owned()];

    let outcome = materialize_runtime(layout, &manifest, &vault);
    assert!(
        outcome.is_err(),
        "a missing secret key must fail materialization"
    );

    assert!(
        !layout.runtime_env_dir().join("app.env").exists(),
        "a partial materialize must unlink the already completed app .env"
    );
    assert!(
        !layout.runtime_env_dir().join("db.env").exists(),
        "the failed db .env must not remain"
    );
    Ok(())
}
