//! Cloudflare originRequest serialization and cloudflared YAML generation tests.

use std::collections::BTreeMap;

use anyhow::Result;
use hl_core::{
    BuildMode, Exposure, IngressConfig, Manifest, NodeConfig, RouteConfig, SourceType, StackConfig,
};
use hl_ingress::cloudflare::OriginRequestConfig;
use hl_ingress::{TunnelRule, render_cloudflared_yaml};

#[test]
fn origin_request_no_tls_verify_serializes_when_set() -> Result<()> {
    let rule = TunnelRule {
        hostname: Some("app.example.com".to_owned()),
        service: "https://traefik:443".to_owned(),
        origin_request: Some(OriginRequestConfig {
            no_tls_verify: Some(true),
        }),
    };

    let json = serde_json::to_value(&rule)?;
    assert_eq!(json["originRequest"]["noTLSVerify"], true);

    let round_trip: TunnelRule = serde_json::from_value(json)?;
    assert_eq!(round_trip, rule);
    Ok(())
}

#[test]
fn origin_request_omitted_when_none() -> Result<()> {
    let rule = TunnelRule {
        hostname: Some("app.example.com".to_owned()),
        service: "http://traefik:80".to_owned(),
        origin_request: None,
    };

    let json = serde_json::to_value(&rule)?;
    assert!(json.get("originRequest").is_none());
    Ok(())
}

#[test]
fn render_cloudflared_yaml_includes_no_tls_verify_for_public_routes() -> Result<()> {
    let mut stacks = BTreeMap::new();
    stacks.insert(
        "web".to_owned(),
        StackConfig {
            source_type: SourceType::Image,
            repo: None,
            branch: None,
            preset: None,
            image: Some("nginx:latest".to_owned()),
            build_mode: BuildMode::Image,
            auto_deploy: false,
            bypass_under_attack: false,
            secrets: Vec::new(),
            volumes: Vec::new(),
            routes: vec![RouteConfig {
                subdomain: "app".to_owned(),
                path_prefix: None,
                priority: None,
                exposure: Exposure::Public,
                service: "web".to_owned(),
                port: 8080,
            }],
            backup: None,
            update: Default::default(),
        },
    );

    let manifest = Manifest {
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
            admin_subdomain: "control".to_owned(),
            reconcile_interval_secs: 60,
            access_emails: Vec::new(),
        },
        backup: None,
        stacks,
    };

    let yaml = render_cloudflared_yaml(&manifest, "tunnel-123");
    assert!(yaml.contains(
        "  - hostname: app.example.com\n    service: https://traefik:443\n    originRequest:\n      noTLSVerify: true\n"
    ));
    assert!(yaml.contains("  - service: http_status:404\n"));
    Ok(())
}

#[test]
fn tunnel_rule_traefik_https_sets_expected_defaults() {
    let rule = TunnelRule::traefik_https("app.example.com");
    assert_eq!(rule.hostname.as_deref(), Some("app.example.com"));
    assert_eq!(rule.service, "https://traefik:443");
    assert_eq!(
        rule.origin_request,
        Some(OriginRequestConfig {
            no_tls_verify: Some(true),
        })
    );
}
