//! MCP issuer policy tests: the manifest node name flows through the canonical TOTP issuer.

use anyhow::Result;

use super::common::NOW;

#[test]
fn mcp_totp_issuer_follows_manifest_node_name() -> Result<()> {
    use std::collections::BTreeMap;

    use hl_core::{BuildMode, IngressConfig, Manifest, NodeConfig, SourceType, StackConfig};
    use hl_mcp::{TOTP_ACCOUNT, totp_issuer};
    use hl_secrets::{TOTP_ISSUER, TotpSeed};

    fn manifest_with_node_name(name: &str) -> Manifest {
        let mut stacks = BTreeMap::new();
        stacks.insert(
            "web_app".to_owned(),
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
                routes: Vec::new(),
                backup: None,
                update: Default::default(),
            },
        );

        Manifest {
            node: NodeConfig {
                name: name.to_owned(),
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
                admin_subdomain: "admin".to_owned(),
                access_emails: Vec::new(),
                reconcile_interval_secs: 60,
            },
            backup: None,
            stacks,
        }
    }

    assert_eq!(
        totp_issuer(&manifest_with_node_name("node-alpha")),
        "node-alpha"
    );
    assert_eq!(
        totp_issuer(&manifest_with_node_name("  node-alpha  ")),
        "node-alpha",
        "a padded manifest node name must trim to the canonical issuer"
    );
    assert_eq!(totp_issuer(&manifest_with_node_name("   ")), TOTP_ISSUER);
    assert_eq!(totp_issuer(&manifest_with_node_name("")), TOTP_ISSUER);

    let seed = TotpSeed::generate();
    let code = seed.generate_code("node-alpha", TOTP_ACCOUNT, NOW)?;
    assert!(
        seed.verify_code(
            &totp_issuer(&manifest_with_node_name(" node-alpha ")),
            TOTP_ACCOUNT,
            &code,
            NOW
        )
        .is_ok(),
        "the MCP issuer must verify codes generated with the trimmed label"
    );
    Ok(())
}
