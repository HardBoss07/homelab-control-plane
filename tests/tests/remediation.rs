//! Regression coverage for audit findings C1, H3, and H4.

use std::collections::BTreeMap;
use std::time::Duration;

use anyhow::Result;
use hl_core::{IngressConfig, Manifest, NodeConfig};
use hl_ingress::write_core_ingress;
use homelab_d::{DeploymentRecord, TriggerSource, pinned_image};
use homelab_tests::TestEnv;

#[test]
fn pinned_image_accepts_repo_and_bare_digests() -> Result<()> {
    let repo_digest = DeploymentRecord {
        image: "ghcr.io/example/web-app:latest".to_owned(),
        digest: "ghcr.io/example/web-app@sha256:abc".to_owned(),
        timestamp: 1,
        trigger: TriggerSource::Manual,
    };
    assert_eq!(
        pinned_image(&repo_digest),
        "ghcr.io/example/web-app@sha256:abc"
    );

    let bare = DeploymentRecord {
        image: "ghcr.io/example/web-app:1.2".to_owned(),
        digest: "sha256:def".to_owned(),
        ..repo_digest
    };
    assert_eq!(pinned_image(&bare), "ghcr.io/example/web-app@sha256:def");

    let not_a_digest = DeploymentRecord {
        digest: "main".to_owned(),
        ..bare
    };
    assert_eq!(
        pinned_image(&not_a_digest),
        "ghcr.io/example/web-app:1.2",
        "a non-digest must fall back to the recorded image"
    );
    Ok(())
}

#[test]
fn backup_interval_follows_manifest_cron() {
    use homelab_d::scheduler::backup_interval;

    assert_eq!(
        backup_interval("0 3 * * *"),
        Duration::from_secs(24 * 60 * 60)
    );
    assert_eq!(backup_interval("* * * * *"), Duration::from_secs(60));
    assert_eq!(backup_interval("0 * * * *"), Duration::from_secs(60 * 60));
    assert_eq!(
        backup_interval("0 */6 * * *"),
        Duration::from_secs(6 * 60 * 60)
    );
    assert_eq!(
        backup_interval("*/15 * * * *"),
        Duration::from_secs(15 * 60)
    );
    assert_eq!(
        backup_interval("0 3 * * 0"),
        Duration::from_secs(7 * 24 * 60 * 60)
    );
    assert_eq!(
        backup_interval("0 3 * * 1"),
        Duration::from_secs(7 * 24 * 60 * 60)
    );
    assert_eq!(
        backup_interval("not a cron"),
        Duration::from_secs(6 * 60 * 60),
        "unrecognized schedules keep the six-hour fallback"
    );
}

fn manifest() -> Manifest {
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
        stacks: BTreeMap::new(),
    }
}

#[test]
fn core_ingress_static_files_define_entrypoints_and_tunnel() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    write_core_ingress(layout, &manifest(), Some("tunnel-123"))?;

    let static_yaml = std::fs::read_to_string(layout.traefik_static_path())?;
    assert!(static_yaml.contains("websecure:"));
    assert!(static_yaml.contains("tailscale:\n    address: \":8443\""));

    let cloudflared = std::fs::read_to_string(layout.cloudflared_config_path())?;
    assert!(cloudflared.contains("tunnel: tunnel-123"));
    assert!(cloudflared.contains("http_status:404"));
    Ok(())
}

#[test]
fn backup_cron_next_due_aligns_to_utc_wall_clock() {
    use homelab_d::scheduler::next_due_after;

    // 2026-01-01T02:59:30Z is 30 seconds before the 03:00 UTC slot.
    assert_eq!(
        next_due_after("0 3 * * *", 1_767_236_370),
        Some(1_767_236_400)
    );
    // At the exact slot, and later in the day, the next slot is the next day.
    assert_eq!(
        next_due_after("0 3 * * *", 1_767_236_400),
        Some(1_767_322_800)
    );
    assert_eq!(
        next_due_after("0 3 * * *", 1_767_277_330),
        Some(1_767_322_800)
    );
    assert_eq!(next_due_after("not a cron", 1_767_236_370), None);
}
