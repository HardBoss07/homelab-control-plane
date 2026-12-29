//! Plan drift for a secret-bearing stack: the scoped `.env` is a deploy-time
//! artifact that apply re-materializes and the guard unlinks after every
//! compose run, so a missing file is the steady state and only a stale file
//! is drift.

use std::collections::BTreeMap;
use std::os::unix::fs::{MetadataExt, PermissionsExt};

use anyhow::Result;
use hl_cli::commands::{apply, plan};
use hl_core::{
    BuildMode, Exposure, IngressConfig, Manifest, NodeConfig, RouteConfig, SourceType, StackConfig,
    homelab_uid_gid, process_is_root,
};
use hl_secrets::{VaultData, remove_stack_env};
use homelab_tests::TestEnv;

fn manifest() -> Manifest {
    let mut stacks = BTreeMap::new();
    stacks.insert(
        "web_app".to_owned(),
        StackConfig {
            source_type: SourceType::Git,
            repo: Some("https://github.com/owner/web-app.git".to_owned()),
            branch: Some("main".to_owned()),
            preset: None,
            image: Some("ghcr.io/owner/web-app:latest".to_owned()),
            build_mode: BuildMode::Ghcr,
            auto_deploy: true,
            bypass_under_attack: false,
            secrets: vec!["API_KEY".to_owned()],
            volumes: Vec::new(),
            routes: vec![RouteConfig {
                subdomain: "app".to_owned(),
                path_prefix: None,
                priority: None,
                exposure: Exposure::Tailscale,
                service: "web".to_owned(),
                port: 8080,
            }],
            backup: None,
            update: Default::default(),
        },
    );
    Manifest {
        node: NodeConfig {
            name: "node".to_owned(),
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
            reconcile_interval_secs: 3_600,
            access_emails: Vec::new(),
        },
        backup: None,
        stacks,
    }
}

fn vault_with_api_key() -> VaultData {
    let mut vault = VaultData::new();
    vault.set_stack_secret("web_app", "API_KEY", "test-value");
    vault
}

#[tokio::test]
async fn plan_missing_secret_env_is_steady_state() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let manifest = manifest();
    let vault = vault_with_api_key();
    apply::render_runtime(layout, &manifest, &vault)?;

    let fresh = plan::build(layout, &manifest, &vault).await?;
    assert!(
        !fresh.stacks[0].env_changed,
        "rendered runtime must match the vault expectation: {:?}",
        fresh.stacks[0]
    );
    assert!(!fresh.stacks[0].recreate);

    // The production deploy guard unlinks the scoped .env after every
    // compose run, so a missing file is the steady state after a deploy
    // and must not report permanent drift.
    remove_stack_env(layout, "web_app")?;
    let guarded = plan::build(layout, &manifest, &vault).await?;
    assert!(
        !guarded.stacks[0].env_changed,
        "a missing scoped .env must not report drift: {:?}",
        guarded.stacks[0]
    );
    assert!(!guarded.stacks[0].recreate);
    assert!(!guarded.changed);
    Ok(())
}

#[tokio::test]
async fn plan_stale_secret_env_is_drift() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let manifest = manifest();
    let vault = vault_with_api_key();
    apply::render_runtime(layout, &manifest, &vault)?;

    std::fs::write(
        layout.stack_env_file("web_app"),
        "API_KEY=rotated-old-value\n",
    )?;
    let stale = plan::build(layout, &manifest, &vault).await?;
    assert!(stale.stacks[0].env_changed);
    assert!(stale.stacks[0].recreate);
    assert!(stale.changed);
    Ok(())
}

#[tokio::test]
async fn materialized_env_ownership_allows_daemon_plan_reads() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let manifest = manifest();
    let vault = vault_with_api_key();
    apply::render_runtime(layout, &manifest, &vault)?;

    let expected_uid = if process_is_root() {
        homelab_uid_gid()?.0
    } else {
        std::fs::metadata(layout.root())?.uid()
    };
    for dir in [layout.runtime_env_dir(), layout.stack_env_dir("web_app")] {
        let meta = std::fs::metadata(&dir)?;
        assert_eq!(
            meta.permissions().mode() & 0o777,
            0o700,
            "runtime env directory {} must stay 0700",
            dir.display()
        );
        assert_eq!(
            meta.uid(),
            expected_uid,
            "runtime env directory {} must be owned by the service account",
            dir.display()
        );
    }
    let file = layout.service_env_file("web_app", "web");
    let meta = std::fs::metadata(&file)?;
    assert_eq!(meta.permissions().mode() & 0o777, 0o600);
    assert_eq!(
        meta.uid(),
        expected_uid,
        "materialized env file must be owned by the service account"
    );

    let report = plan::build(layout, &manifest, &vault).await?;
    assert!(!report.stacks[0].env_changed);
    assert!(!report.changed);
    Ok(())
}
