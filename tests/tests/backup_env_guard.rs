//! F-04 regression coverage: backup bootstrap must unlink scoped `.env`
//! files when materialization or boot fails partway through the manifest.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use hl_backup::{
    BackupCredentials, BackupError, BackupResult, CommandOutput, CommandRunner, CommandSpec,
    ComposeBootstrapper, StackBootstrapper, bootstrap_restore,
};
use hl_core::{BuildMode, IngressConfig, Manifest, NodeConfig, SourceType, StackConfig};
use hl_secrets::{VaultData, materialize_stack_env};
use homelab_tests::TestEnv;

/// A runner that succeeds for every command bootstrap_restore issues.
struct AlwaysSuccessRunner;

impl CommandRunner for AlwaysSuccessRunner {
    fn run(&self, _command: &CommandSpec) -> BackupResult<CommandOutput> {
        Ok(CommandOutput::success(Vec::new()))
    }
}

/// A bootstrapper that fails for the database stack and succeeds for others.
struct FailOnDbBootstrapper;

impl StackBootstrapper for FailOnDbBootstrapper {
    fn boot(&self, stack: &str) -> BackupResult<()> {
        if stack == "db" {
            Err(BackupError::CommandFailed {
                stack: "db".to_owned(),
                program: "docker".into(),
                detail: "compose up failed".into(),
            })
        } else {
            Ok(())
        }
    }
}

fn manifest() -> Manifest {
    let mut stacks = BTreeMap::new();
    stacks.insert(
        "db".to_owned(),
        StackConfig {
            source_type: SourceType::Image,
            repo: None,
            branch: None,
            preset: None,
            image: Some("postgres:16".to_owned()),
            build_mode: BuildMode::Image,
            auto_deploy: false,
            secrets: vec!["POSTGRES_PASSWORD".to_owned()],
            volumes: Vec::new(),
            routes: Vec::new(),
            backup: None,
            update: Default::default(),
        },
    );
    stacks.insert(
        "app".to_owned(),
        StackConfig {
            source_type: SourceType::Image,
            repo: None,
            branch: None,
            preset: None,
            image: Some("ghcr.io/example/app:1".to_owned()),
            build_mode: BuildMode::Image,
            auto_deploy: false,
            secrets: vec!["DATABASE_URL".to_owned()],
            volumes: Vec::new(),
            routes: Vec::new(),
            backup: None,
            update: Default::default(),
        },
    );
    Manifest {
        node: NodeConfig {
            name: "node-01".to_owned(),
            domain: "example.com".to_owned(),
            tailscale_ip: "100.64.0.1".to_owned(),
            proxy_network: "proxy-net".to_owned(),
            proxy_cidr: None,
        },
        ingress: IngressConfig {
            provider: "cloudflare".to_owned(),
            cf_api_token_key: "CF_API_TOKEN".to_owned(),
            cf_account_id_key: "CF_ACCOUNT_ID".to_owned(),
            cf_zone_id_key: "CF_ZONE_ID".to_owned(),
            cf_tunnel_id_key: "CF_TUNNEL_ID".to_owned(),
            admin_subdomain: "control".into(),
            reconcile_interval_secs: 60,
            access_emails: Vec::new(),
        },
        backup: None,
        stacks,
    }
}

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
