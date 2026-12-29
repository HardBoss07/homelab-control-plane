//! `hl-cli plan` must report bind source directories that `apply` creates.
//!
//! Docker rejects `compose up` when a bind source directory is absent on the
//! host. The plan scans the rendered Compose document and lists the missing
//! directories under the data root, but a missing directory must never flip
//! the `changed` verdict or mark the stack for recreation.

use std::collections::BTreeMap;

use anyhow::Result;
use hl_cli::commands::{apply, plan};
use hl_core::{
    BuildMode, Exposure, IngressConfig, Manifest, NodeConfig, RouteConfig, SourceType, StackConfig,
    VolumeMapping,
};
use hl_secrets::VaultData;
use homelab_tests::TestEnv;

/// Builds a one-stack manifest whose service declares a data volume.
fn manifest_with_volume() -> Manifest {
    let mut stacks = BTreeMap::new();
    stacks.insert(
        "nextcloud".to_owned(),
        StackConfig {
            source_type: SourceType::Image,
            repo: None,
            branch: None,
            preset: None,
            image: Some("nextcloud:latest".to_owned()),
            build_mode: BuildMode::Image,
            auto_deploy: true,
            bypass_under_attack: false,
            secrets: Vec::new(),
            volumes: vec![VolumeMapping {
                container_service: "nextcloud".to_owned(),
                container_path: "/var/www/html".to_owned(),
                host_subpath: "var-www-html".to_owned(),
                uid: None,
                gid: None,
            }],
            routes: vec![RouteConfig {
                subdomain: "cloud".to_owned(),
                path_prefix: None,
                priority: None,
                exposure: Exposure::Tailscale,
                service: "nextcloud".to_owned(),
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
async fn plan_reports_missing_bind_dirs_that_apply_creates() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let plan_manifest = manifest_with_volume();
    std::fs::write(layout.manifest_path(), plan_manifest.to_toml_string()?)?;
    let vault = VaultData::new();

    // Fresh state: the bind source directory does not exist yet, so the plan
    // must report it as something `apply` will create before `compose up`.
    let expected = layout.stack_data_dir("nextcloud").join("var-www-html");
    let first = plan::build(layout, &plan_manifest, &vault).await?;
    assert_eq!(
        first.stacks[0].missing_bind_dirs,
        vec![expected.display().to_string()],
        "plan must report the bind directory that apply will create"
    );
    let text = plan::render(&first, false)?;
    assert!(
        text.contains("bind source dir(s) missing, apply will create"),
        "the human-readable plan must call out the missing directory: {text}"
    );
    assert!(
        text.contains(&expected.display().to_string()),
        "the human-readable plan must name the missing directory: {text}"
    );

    // After rendering the runtime files the directory exists and the stack is
    // up to date. Deleting only the data directory must not flip the `changed`
    // verdict: missing bind directories are informational, not a recreation.
    apply::render_runtime(layout, &plan_manifest, &vault)?;
    std::fs::remove_dir_all(&expected)?;
    let second = plan::build(layout, &plan_manifest, &vault).await?;
    assert!(
        !second.stacks[0].recreate,
        "a missing data directory must not mark the stack for recreation"
    );
    assert!(
        !second.changed,
        "missing bind directories must not affect the changed verdict"
    );
    assert_eq!(
        second.stacks[0].missing_bind_dirs,
        vec![expected.display().to_string()],
        "plan must still report the directory even when the stack is up to date"
    );
    Ok(())
}
