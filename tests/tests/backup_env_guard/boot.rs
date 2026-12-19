//! Boot cleanup: every boot failure path must unlink the scoped `.env` of
//! the failing stack and of stacks that never booted.

use anyhow::Result;
use hl_backup::{
    BackupCredentials, ComposeBootstrapper, StackBootstrapper, boot_stacks, bootstrap_restore,
    materialize_runtime,
};
use hl_secrets::{VaultData, materialize_stack_env};
use homelab_tests::TestEnv;

use crate::fixtures::{AlwaysSuccessRunner, FailOnDbBootstrapper, manifest};

#[test]
fn failed_boot_unlinks_every_scoped_env() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();

    let mut vault = VaultData::new();
    vault.set_stack_secret("db", "POSTGRES_PASSWORD", "db-secret");
    vault.set_stack_secret("app", "DATABASE_URL", "postgres://db/app");

    let credentials = BackupCredentials::new("file:///tmp/repo", "password")?;
    let outcome = bootstrap_restore(
        layout,
        &manifest(),
        &vault,
        &credentials,
        &AlwaysSuccessRunner,
        &FailOnDbBootstrapper,
        Some("latest"),
    );
    assert!(outcome.is_err(), "a failing boot must report an error");

    assert!(
        !layout.runtime_env_dir().join("db.env").exists(),
        "a failed boot must unlink the failing stack .env"
    );
    assert!(
        !layout.runtime_env_dir().join("app.env").exists(),
        "a failed boot must unlink the never-booted stack .env"
    );
    Ok(())
}

#[test]
fn compose_boot_early_return_unlinks_scoped_env() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();

    let vault = VaultData::new();
    let env_path = materialize_stack_env(layout, "db", &vault, &[])?;
    assert!(env_path.is_file(), "the scoped .env must exist before boot");

    // An override file without an upstream compose file triggers the early
    // return inside ComposeBootstrapper::boot.
    std::fs::create_dir_all(layout.runtime_stack_dir("db"))?;
    std::fs::write(
        layout.runtime_stack_dir("db").join("compose.override.yml"),
        "",
    )?;

    let manifest = manifest();
    let bootstrapper = ComposeBootstrapper::new(layout, &manifest, &AlwaysSuccessRunner);
    let outcome = bootstrapper.boot("db");
    assert!(
        outcome.is_err(),
        "a missing upstream compose file must report an error"
    );

    assert!(
        !env_path.exists(),
        "the boot early return must unlink the scoped .env via the guard"
    );
    Ok(())
}

#[test]
fn boot_stacks_partial_failure_unlinks_remaining_envs() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();

    let mut vault = VaultData::new();
    vault.set_stack_secret("db", "POSTGRES_PASSWORD", "db-secret");
    vault.set_stack_secret("app", "DATABASE_URL", "postgres://db/app");

    let manifest = manifest();
    // Materialize both scoped `.env` files before booting.
    materialize_runtime(layout, &manifest, &vault)?;
    assert!(
        layout.runtime_env_dir().join("db.env").exists(),
        "db .env must exist before boot"
    );
    assert!(
        layout.runtime_env_dir().join("app.env").exists(),
        "app .env must exist before boot"
    );

    // db is a database stack, so it boots first and fails. app never boots.
    let outcome = boot_stacks(layout, &manifest, &FailOnDbBootstrapper);
    assert!(outcome.is_err(), "a failing boot must report an error");

    assert!(
        !layout.runtime_env_dir().join("db.env").exists(),
        "a partial boot must unlink the failing stack .env"
    );
    assert!(
        !layout.runtime_env_dir().join("app.env").exists(),
        "a partial boot must unlink the never-booted stack .env"
    );
    Ok(())
}
