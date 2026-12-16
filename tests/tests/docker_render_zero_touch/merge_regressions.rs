//! Regression cases for preset environment merging and init-perms ownership.

use anyhow::{Context, Result};
use hl_core::{Exposure, RouteConfig, SourceType, VolumeMapping};
use homelab_tests::TestEnv;

use super::stack_config;

#[test]
fn preset_env_merges_map_and_sequence_environments_without_overwriting() -> Result<()> {
    use hl_docker::render::preset_env::{DEFAULT_PROXY_CIDR, apply_preset_env};
    use serde_json::{Map, json};

    let env = TestEnv::new()?;
    let layout = env.layout();
    std::fs::write(
        layout.manifest_path(),
        r#"[node]
name = "node-01"
domain = "example.com"
tailscale_ip = "100.64.0.10"
proxy_network = "proxy-net"

[ingress]
provider = "cloudflare"
cf_api_token_key = "CF_API_TOKEN"
cf_account_id_key = "CF_ACCOUNT_ID"
cf_zone_id_key = "CF_ZONE_ID"
cf_tunnel_id_key = "CF_TUNNEL_ID"
"#,
    )?;

    let mut stack = stack_config(SourceType::Preset);
    stack.preset = Some("nextcloud".to_owned());
    stack.volumes.clear();
    stack.routes = vec![RouteConfig {
        subdomain: "files".to_owned(),
        path_prefix: None,
        priority: None,
        exposure: Exposure::Public,
        service: "nextcloud".to_owned(),
        port: 80,
    }];

    let mut map_body = Map::new();
    map_body.insert(
        "environment".to_owned(),
        json!({
            "MYSQL_PASSWORD": "keep-me",
            "OVERWRITEPROTOCOL": "http",
        }),
    );
    apply_preset_env(
        layout,
        &stack,
        "nextcloud",
        Some("example.com"),
        &mut map_body,
    );
    let merged = &map_body["environment"];
    assert_eq!(merged["MYSQL_PASSWORD"].as_str(), Some("keep-me"));
    assert_eq!(merged["OVERWRITEPROTOCOL"].as_str(), Some("http"));
    assert_eq!(
        merged["NEXTCLOUD_TRUSTED_DOMAINS"].as_str(),
        Some("files.example.com")
    );
    assert_eq!(
        merged["OVERWRITECLIURL"].as_str(),
        Some("https://files.example.com")
    );
    assert_eq!(merged["TRUSTED_PROXIES"].as_str(), Some(DEFAULT_PROXY_CIDR));

    let mut sequence_body = Map::new();
    sequence_body.insert(
        "environment".to_owned(),
        json!([
            "MYSQL_PASSWORD=keep-me",
            "OVERWRITEPROTOCOL=http",
            "BARE_FLAG",
        ]),
    );
    apply_preset_env(
        layout,
        &stack,
        "nextcloud",
        Some("example.com"),
        &mut sequence_body,
    );
    let merged = &sequence_body["environment"];
    assert_eq!(merged["MYSQL_PASSWORD"].as_str(), Some("keep-me"));
    assert_eq!(merged["OVERWRITEPROTOCOL"].as_str(), Some("http"));
    assert!(
        merged
            .get("BARE_FLAG")
            .is_some_and(serde_json::Value::is_null)
    );
    assert_eq!(
        merged["NEXTCLOUD_TRUSTED_DOMAINS"].as_str(),
        Some("files.example.com")
    );

    let mut domainless_body = Map::new();
    apply_preset_env(layout, &stack, "nextcloud", None, &mut domainless_body);
    if let Some(environment) = domainless_body.get("environment") {
        assert!(environment.get("OVERWRITECLIURL").is_none());
    }
    Ok(())
}

#[test]
fn preset_env_trusts_every_route_host() -> Result<()> {
    use hl_docker::render::preset_env::apply_preset_env;
    use serde_json::Map;

    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut stack = stack_config(SourceType::Preset);
    stack.preset = Some("nextcloud".to_owned());
    stack.volumes.clear();
    stack.routes = vec![
        RouteConfig {
            subdomain: "files".to_owned(),
            path_prefix: None,
            priority: None,
            exposure: Exposure::Public,
            service: "nextcloud".to_owned(),
            port: 80,
        },
        RouteConfig {
            subdomain: "docs".to_owned(),
            path_prefix: None,
            priority: None,
            exposure: Exposure::Public,
            service: "nextcloud".to_owned(),
            port: 80,
        },
        RouteConfig {
            subdomain: "  ".to_owned(),
            path_prefix: None,
            priority: None,
            exposure: Exposure::Internal,
            service: "nextcloud".to_owned(),
            port: 80,
        },
    ];

    let mut body = Map::new();
    apply_preset_env(
        layout,
        &stack,
        "nextcloud",
        Some("example.com"),
        &mut body,
    );
    let environment = &body["environment"];
    assert_eq!(
        environment["NEXTCLOUD_TRUSTED_DOMAINS"].as_str(),
        Some("files.example.com docs.example.com")
    );
    assert_eq!(
        environment["OVERWRITECLIURL"].as_str(),
        Some("https://files.example.com")
    );
    Ok(())
}

#[test]
fn init_perms_preserves_sequence_depends_on_and_skips_unowned_volumes() -> Result<()> {
    use hl_docker::render::init_perms::add_init_services;
    use serde_json::{Map, json};

    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut stack = stack_config(SourceType::Git);
    stack.volumes = vec![
        VolumeMapping {
            container_service: "web".to_owned(),
            container_path: "/data".to_owned(),
            host_subpath: "data".to_owned(),
            uid: Some(1000),
            gid: Some(1000),
        },
        VolumeMapping {
            container_service: "web".to_owned(),
            container_path: "/cache".to_owned(),
            host_subpath: "cache".to_owned(),
            uid: None,
            gid: None,
        },
    ];

    let mut services = Map::new();
    services.insert("db".to_owned(), json!({ "image": "postgres:16" }));
    services.insert(
        "web".to_owned(),
        json!({ "image": "web:latest", "depends_on": ["db"] }),
    );

    add_init_services(layout, "user_app", &stack, &mut services);

    let web = services.get("web").context("web service must exist")?;
    assert_eq!(
        web["depends_on"]["db"]["condition"].as_str(),
        Some("service_started")
    );
    assert_eq!(
        web["depends_on"]["init-perms-web"]["condition"].as_str(),
        Some("service_completed_successfully")
    );
    let init = services
        .get("init-perms-web")
        .context("init-perms service must exist")?;
    let binds = init["volumes"]
        .as_array()
        .context("init binds must be a list")?;
    assert_eq!(binds.len(), 1);
    let bind = binds[0].as_str().unwrap_or_default();
    assert!(bind.ends_with(":/data"), "unexpected bind: {bind}");
    assert!(!bind.contains("/cache"));
    let script = init["entrypoint"][2].as_str().unwrap_or_default();
    assert!(
        script.contains("chown -R 1000:1000 /data"),
        "unexpected init script: {script}"
    );
    assert!(!script.contains("/cache"));
    Ok(())
}
