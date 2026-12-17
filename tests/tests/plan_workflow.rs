//! Read-only `hl-cli plan` diff without filesystem or remote mutations.

use anyhow::Result;
use hl_cli::commands::{apply, plan};
use hl_core::{
    BuildMode, Exposure, IngressConfig, Manifest, NodeConfig, RouteConfig, SourceType, StackConfig,
};
use hl_secrets::VaultData;
use homelab_tests::TestEnv;
use serde_json::Value;
use std::collections::BTreeMap;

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
            secrets: Vec::new(),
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

#[tokio::test]
async fn plan_is_read_only_and_reports_pending_recreations() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let manifest = manifest();
    std::fs::write(layout.manifest_path(), manifest.to_toml_string()?)?;
    let vault = VaultData::new();

    let first = plan::build(layout, &manifest, &vault).await?;
    assert!(first.changed);
    assert!(!first.ingress.current_present);
    assert_eq!(first.ingress.routers_added.len(), 2);
    assert!(first.stacks[0].recreate);
    assert!(first.dns.skipped, "no Cloudflare credentials must skip DNS");

    assert!(
        !layout.traefik_dynamic_path().exists(),
        "plan must not write dynamic.yml"
    );
    assert!(
        !hl_docker::standalone_file_path(layout, "web_app").exists(),
        "plan must not write compose files"
    );

    let json: Value = serde_json::from_str(&plan::render(&first, true))?;
    assert_eq!(json["changed"].as_bool(), Some(true));

    apply::render_runtime(layout, &manifest, &vault)?;
    let second = plan::build(layout, &manifest, &vault).await?;
    assert!(!second.changed, "rendered runtime must match the plan");
    assert!(second.ingress.current_present);
    let text = plan::render(&second, false);
    assert!(text.contains("no changes"));
    Ok(())
}

#[tokio::test]
async fn plan_flags_in_place_compose_edits() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let manifest = manifest();
    std::fs::write(layout.manifest_path(), manifest.to_toml_string()?)?;
    let vault = VaultData::new();
    apply::render_runtime(layout, &manifest, &vault)?;

    std::fs::write(
        hl_docker::standalone_file_path(layout, "web_app"),
        b"sentinel: true\n",
    )?;
    let report = plan::build(layout, &manifest, &vault).await?;
    assert!(report.changed);
    assert!(report.stacks[0].compose_changed);
    Ok(())
}

#[tokio::test]
async fn plan_runs_without_vault_or_identity() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    std::fs::write(layout.manifest_path(), manifest().to_toml_string()?)?;
    let exit = plan::run(layout, false, false).await?;
    assert_eq!(exit, 0);
    assert!(
        !hl_cli::identity::identity_path(layout).exists(),
        "plan must not require an age identity when the vault is absent"
    );
    Ok(())
}
