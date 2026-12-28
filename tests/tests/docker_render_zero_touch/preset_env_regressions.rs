//! Regression cases for manifest proxy CIDR and service-scoped preset env.

use anyhow::Result;
use hl_core::{Exposure, RouteConfig, SourceType, VolumeMapping};
use homelab_tests::TestEnv;

use super::stack_config;

#[test]
fn preset_env_applies_primary_templates_when_route_uses_custom_service() -> Result<()> {
    use hl_docker::render::preset_env::apply_preset_env;
    use serde_json::Map;

    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut stack = stack_config(SourceType::Preset);
    stack.preset = Some("nextcloud".to_owned());
    stack.volumes.clear();
    stack.routes = vec![RouteConfig {
        subdomain: "files".to_owned(),
        path_prefix: None,
        priority: None,
        exposure: Exposure::Public,
        service: "cloud".to_owned(),
        port: 80,
    }];

    let mut body = Map::new();
    apply_preset_env(layout, &stack, "cloud", Some("example.com"), &mut body);
    let env = &body["environment"];
    assert_eq!(
        env["NEXTCLOUD_TRUSTED_DOMAINS"].as_str(),
        Some("files.example.com")
    );
    assert_eq!(env["OVERWRITEPROTOCOL"].as_str(), Some("https"));
    Ok(())
}

#[test]
fn standalone_preset_renders_companion_images_and_networks() -> Result<()> {
    use hl_docker::write_stack_compose;
    use serde_yaml_ng::Value;

    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut stack = stack_config(SourceType::Preset);
    stack.preset = Some("nextcloud".to_owned());
    stack.image = None;
    stack.volumes = vec![
        VolumeMapping {
            container_service: "nextcloud".to_owned(),
            container_path: "/var/www/html".to_owned(),
            host_subpath: "data".to_owned(),
            uid: Some(33),
            gid: Some(33),
        },
        VolumeMapping {
            container_service: "nextcloud_db".to_owned(),
            container_path: "/var/lib/mysql".to_owned(),
            host_subpath: "db".to_owned(),
            uid: Some(999),
            gid: Some(999),
        },
    ];
    stack.routes = vec![RouteConfig {
        subdomain: "files".to_owned(),
        path_prefix: None,
        priority: None,
        exposure: Exposure::Public,
        service: "nextcloud".to_owned(),
        port: 80,
    }];

    let artifact = write_stack_compose(layout, "cloud", &stack)?;
    let document: Value = serde_yaml_ng::from_str(&artifact.yaml)?;
    let services = &document["services"];

    assert_eq!(
        services["nextcloud"]["image"].as_str(),
        Some("nextcloud")
    );
    assert_eq!(
        services["nextcloud_db"]["image"].as_str(),
        Some("mariadb:11")
    );
    assert_eq!(
        services["nextcloud"]["networks"][0].as_str(),
        Some("proxy-net")
    );
    assert_eq!(
        services["nextcloud"]["networks"][1].as_str(),
        Some("cloud-internal")
    );
    assert_eq!(
        services["nextcloud_db"]["networks"]
            .as_sequence()
            .map(Vec::len),
        Some(1),
        "database services must join only the per-stack network"
    );
    assert_eq!(
        services["nextcloud_db"]["networks"][0].as_str(),
        Some("cloud-internal")
    );
    let env = &services["nextcloud"]["environment"];
    assert_eq!(env["MYSQL_HOST"].as_str(), Some("nextcloud_db"));
    assert_eq!(env["MYSQL_DATABASE"].as_str(), Some("nextcloud"));
    assert_eq!(env["MYSQL_USER"].as_str(), Some("nextcloud"));
    assert_eq!(env["NEXTCLOUD_ADMIN_USER"].as_str(), Some("admin"));
    let db_env = &services["nextcloud_db"]["environment"];
    assert_eq!(db_env["MYSQL_DATABASE"].as_str(), Some("nextcloud"));
    assert_eq!(db_env["MYSQL_USER"].as_str(), Some("nextcloud"));
    let health = services["nextcloud"]["healthcheck"]["test"][1]
        .as_str()
        .unwrap_or_default();
    assert!(
        health.contains("status.php"),
        "unexpected healthcheck: {health}"
    );
    assert!(
        services["nextcloud_db"]["healthcheck"]["test"][1]
            .as_str()
            .is_some_and(|test| test.contains("healthcheck.sh"))
    );

    assert!(services["init-perms-nextcloud"].as_mapping().is_some());
    assert!(services["init-perms-nextcloud_db"].as_mapping().is_some());
    assert_eq!(
        services["nextcloud"]["depends_on"]["init-perms-nextcloud"]["condition"].as_str(),
        Some("service_completed_successfully")
    );
    assert_eq!(
        services["nextcloud_db"]["depends_on"]["init-perms-nextcloud_db"]["condition"].as_str(),
        Some("service_completed_successfully")
    );
    Ok(())
}

#[test]
fn preset_env_uses_manifest_proxy_cidr_override() -> Result<()> {
    use hl_docker::render::preset_env::apply_preset_env;
    use serde_json::Map;

    let env = TestEnv::new()?;
    let layout = env.layout();
    std::fs::write(
        layout.manifest_path(),
        r#"[node]
name = "node-01"
domain = "example.com"
tailscale_ip = "100.64.0.10"
proxy_network = "proxy-net"
proxy_cidr = "10.89.0.0/16"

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

    let mut body = Map::new();
    apply_preset_env(layout, &stack, "nextcloud", Some("example.com"), &mut body);
    assert_eq!(
        body["environment"]["TRUSTED_PROXIES"].as_str(),
        Some("10.89.0.0/16")
    );
    Ok(())
}

#[test]
fn preset_env_targets_templates_by_service() -> Result<()> {
    use hl_docker::render::preset_env::apply_preset_env;
    use serde_json::Map;

    let env = TestEnv::new()?;
    let layout = env.layout();
    std::fs::create_dir_all(layout.presets_dir())?;
    std::fs::write(
        layout.presets_dir().join("multi.toml"),
        r#"
name = "multi"
image = "example/web:1"
ports = [80]
volumes = [
  { host_subpath = "data", container_path = "/data", uid = 33, gid = 33 },
  { service = "multi_db", host_subpath = "db", container_path = "/var/lib/mysql", uid = 999, gid = 999 },
]

[[env_templates]]
key = "WEB_HOST"
template = "{host}"

[[env_templates]]
key = "DB_HOST"
template = "db.{host}"
service = "multi_db"
"#,
    )?;

    let mut stack = stack_config(SourceType::Preset);
    stack.preset = Some("multi".to_owned());
    stack.volumes = vec![VolumeMapping {
        container_service: "multi_db".to_owned(),
        container_path: "/var/lib/mysql".to_owned(),
        host_subpath: "db".to_owned(),
        uid: Some(999),
        gid: Some(999),
    }];
    stack.routes = vec![RouteConfig {
        subdomain: "app".to_owned(),
        path_prefix: None,
        priority: None,
        exposure: Exposure::Public,
        service: "multi".to_owned(),
        port: 80,
    }];

    let mut web = Map::new();
    apply_preset_env(layout, &stack, "multi", Some("example.com"), &mut web);
    let web_env = &web["environment"];
    assert_eq!(web_env["WEB_HOST"].as_str(), Some("app.example.com"));
    assert!(web_env.get("DB_HOST").is_none());

    let mut db = Map::new();
    apply_preset_env(layout, &stack, "multi_db", Some("example.com"), &mut db);
    let db_env = &db["environment"];
    assert_eq!(db_env["DB_HOST"].as_str(), Some("db.app.example.com"));
    assert!(db_env.get("WEB_HOST").is_none());
    Ok(())
}
