//! Doctor host diagnostics: QUIC receive buffer and hostname DNS checks.
//!
//! These tests stay 100% offline. The DNS failure branch uses the RFC 6761
//! reserved ".invalid" TLD, which can never resolve, so the check still
//! proves the doctor catches the missing-CNAME failure mode behind
//! Cloudflare Error 1033 without any live network dependency.

use anyhow::Result;
use hl_cli::commands::doctor::{checks::CheckStatus, host};
use hl_core::{
    BuildMode, Exposure, IngressConfig, Manifest, NodeConfig, RouteConfig, SourceType, StackConfig,
};
use homelab_tests::TestEnv;

#[test]
fn quic_rmem_verdict_covers_every_branch() -> Result<()> {
    let enough = host::quic_rmem_verdict(Some(host::QUIC_RMEM_MAX_BYTES));
    assert_eq!(enough.status, CheckStatus::Pass);

    let low = host::quic_rmem_verdict(Some(host::QUIC_RMEM_MAX_BYTES - 1));
    assert_eq!(
        low.status,
        CheckStatus::Warn,
        "low buffer must warn, never fail"
    );
    assert!(
        low.detail.contains("sudo sysctl -w net.core.rmem_max="),
        "the warning must name the exact fix: {}",
        low.detail
    );

    let unknown = host::quic_rmem_verdict(None);
    assert_eq!(unknown.status, CheckStatus::Warn);
    Ok(())
}

#[test]
fn dns_check_skips_without_a_manifest() -> Result<()> {
    let env = TestEnv::new()?;
    let check = host::check_dns_resolution(env.layout());
    assert_eq!(check.status, CheckStatus::Skip);
    assert!(check.detail.contains("hl-cli init"));
    Ok(())
}

#[test]
fn dns_check_fails_for_an_unresolvable_hostname() -> Result<()> {
    let env = TestEnv::new()?;
    let manifest = Manifest {
        node: NodeConfig {
            name: "node-01".into(),
            domain: "hl-test.invalid".into(),
            tailscale_ip: "100.64.0.1".into(),
            proxy_network: "proxy-net".into(),
            proxy_cidr: None,
        },
        ingress: IngressConfig {
            provider: "cloudflare".into(),
            cf_api_token_key: "CF_API_TOKEN".into(),
            cf_account_id_key: "CF_ACCOUNT_ID".into(),
            cf_zone_id_key: "CF_ZONE_ID".into(),
            cf_tunnel_id_key: "CF_TUNNEL_ID".into(),
            admin_subdomain: "control".into(),
            reconcile_interval_secs: 60,
            access_emails: Vec::new(),
        },
        backup: None,
        stacks: std::collections::BTreeMap::from([(
            "public_app".to_owned(),
            StackConfig {
                source_type: SourceType::Image,
                repo: None,
                branch: None,
                preset: None,
                image: Some("example/public_app:1".into()),
                build_mode: BuildMode::Image,
                auto_deploy: false,
                secrets: Vec::new(),
                volumes: Vec::new(),
                routes: vec![RouteConfig {
                    subdomain: "app".into(),
                    path_prefix: None,
                    priority: None,
                    exposure: Exposure::Public,
                    service: "public_app".into(),
                    port: 8080,
                }],
                backup: None,
                update: Default::default(),
            },
        )]),
    };
    std::fs::write(env.layout().manifest_path(), manifest.to_toml_string()?)?;

    let check = host::check_dns_resolution(env.layout());
    assert_eq!(check.status, CheckStatus::Fail);
    assert!(
        check.detail.contains("does not resolve"),
        "the failure must name the unresolvable hostname: {}",
        check.detail
    );
    assert!(check.detail.contains("hl-cli apply"));
    Ok(())
}
