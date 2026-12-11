use std::collections::BTreeMap;

use hl_core::{
    BuildMode, Exposure, IngressConfig, Manifest, NodeConfig, RouteConfig, SourceType, StackConfig,
};

pub fn make_manifest() -> Manifest {
    let mut stacks = BTreeMap::new();
    for (name, exposure, subdomain) in [
        ("public_app", Exposure::Public, "app"),
        ("zero_app", Exposure::ZeroTrust, "admin"),
        ("tail_app", Exposure::Tailscale, "private"),
        ("internal_app", Exposure::Internal, ""),
    ] {
        stacks.insert(
            name.to_owned(),
            StackConfig {
                source_type: SourceType::Image,
                repo: None,
                branch: None,
                preset: None,
                image: Some(format!("example/{name}:1")),
                build_mode: BuildMode::Image,
                auto_deploy: false,
                secrets: Vec::new(),
                volumes: Vec::new(),
                routes: vec![RouteConfig {
                    subdomain: subdomain.to_owned(),
                    path_prefix: None,
                    priority: None,
                    exposure,
                    service: name.to_owned(),
                    port: 8080,
                }],
                backup: None,
            },
        );
    }

    Manifest {
        node: NodeConfig {
            name: "node-01".into(),
            domain: "example.com".into(),
            tailscale_ip: "100.64.0.1".into(),
            proxy_network: "proxy-net".into(),
        },
        ingress: IngressConfig {
            provider: "cloudflare".into(),
            cf_api_token_key: "CF_API_TOKEN".into(),
            cf_account_id_key: "CF_ACCOUNT_ID".into(),
            cf_zone_id_key: "CF_ZONE_ID".into(),
            cf_tunnel_id_key: "CF_TUNNEL_ID".into(),
            reconcile_interval_secs: 60,
            access_emails: Vec::new(),
        },
        backup: None,
        stacks,
    }
}
