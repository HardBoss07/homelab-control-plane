//! Doctor host diagnostics: QUIC buffer ceilings and hostname DNS checks.
//!
//! These tests stay 100% offline. The DNS failure branch uses the RFC 6761
//! reserved ".invalid" TLD, which can never resolve, so the check still
//! proves the doctor catches the missing-CNAME failure mode behind
//! Cloudflare Error 1033 without any live network dependency.

use anyhow::Result;
use hl_cli::commands::doctor::{checks::CheckStatus, host};
use hl_cli::rmem::QUIC_BUFFER_TARGET_BYTES;
use hl_core::{
    BuildMode, Exposure, IngressConfig, Manifest, NodeConfig, RouteConfig, SourceType, StackConfig,
};
use homelab_tests::TestEnv;

#[test]
fn quic_buffer_verdict_covers_every_branch() -> Result<()> {
    let target = QUIC_BUFFER_TARGET_BYTES;

    let enough = host::quic_buffer_verdict([Some(target), Some(target)]);
    assert_eq!(enough.status, CheckStatus::Pass);
    assert!(
        enough.detail.contains("net.core.rmem_max") && enough.detail.contains("net.core.wmem_max"),
        "the passing detail must name both knobs: {}",
        enough.detail
    );

    let rmem_only = host::quic_buffer_verdict([Some(target - 1), Some(target)]);
    assert_eq!(rmem_only.status, CheckStatus::Warn);
    assert!(
        rmem_only
            .detail
            .contains("sudo sysctl -w net.core.rmem_max="),
        "the warning must name the exact rmem fix: {}",
        rmem_only.detail
    );
    assert!(
        !rmem_only.detail.contains("net.core.wmem_max is"),
        "the healthy wmem must not be reported: {}",
        rmem_only.detail
    );

    let wmem_only = host::quic_buffer_verdict([Some(target), Some(target - 1)]);
    assert_eq!(wmem_only.status, CheckStatus::Warn);
    assert!(
        wmem_only
            .detail
            .contains("sudo sysctl -w net.core.wmem_max="),
        "the warning must name the exact wmem fix: {}",
        wmem_only.detail
    );
    assert!(
        !wmem_only.detail.contains("net.core.rmem_max is"),
        "the healthy rmem must not be reported: {}",
        wmem_only.detail
    );

    let both_low = host::quic_buffer_verdict([Some(target - 1), Some(target - 1)]);
    assert_eq!(both_low.status, CheckStatus::Warn);
    assert!(
        both_low.detail.contains("net.core.rmem_max is")
            && both_low.detail.contains("net.core.wmem_max is"),
        "both knobs must appear in the warning: {}",
        both_low.detail
    );

    let unknown = host::quic_buffer_verdict([None, None]);
    assert_eq!(unknown.status, CheckStatus::Warn);
    assert!(unknown.detail.contains("net.core.rmem_max"));
    assert!(unknown.detail.contains("net.core.wmem_max"));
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
                bypass_under_attack: false,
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

#[test]
fn uid_parser_and_collision_verdict_warn_without_failing() -> Result<()> {
    assert_eq!(host::parse_uid_output(" 951\n"), Some(951));
    assert_eq!(host::parse_uid_output("not-a-uid"), None);
    assert_eq!(host::parse_uid_output(""), None);

    for colliding in [33, 999, 1000] {
        let check = host::service_account_uid_verdict(Some(colliding));
        assert_eq!(
            check.status,
            CheckStatus::Warn,
            "uid {colliding} must warn during migration, never fail"
        );
        assert!(
            check.detail.contains("userns-remap"),
            "warning must tell operators not to use Docker userns-remap: {}",
            check.detail
        );
    }

    let safe = host::service_account_uid_verdict(Some(950));
    assert_eq!(safe.status, CheckStatus::Pass);

    let missing = host::service_account_uid_verdict(None);
    assert_eq!(missing.status, CheckStatus::Warn);
    Ok(())
}

#[test]
fn uid_check_is_part_of_the_doctor_report() -> Result<()> {
    let env = TestEnv::new()?;
    let options = hl_cli::commands::doctor::DoctorOptions::default();
    let checks = hl_cli::commands::doctor::collect_checks(env.layout(), &options);
    assert!(
        checks
            .iter()
            .any(|check| check.name == "service account uid"),
        "doctor report must include the homelab uid collision check"
    );
    Ok(())
}
