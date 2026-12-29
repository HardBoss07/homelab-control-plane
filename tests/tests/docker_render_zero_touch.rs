//! Zero-touch onboarding behavior: volume ownership and preset proxy defaults.

#[path = "docker_render_zero_touch/init_perms_guard.rs"]
mod init_perms_guard;
#[path = "docker_render_zero_touch/merge_regressions.rs"]
mod merge_regressions;
#[path = "docker_render_zero_touch/preset_env_regressions.rs"]
mod preset_env_regressions;
#[path = "docker_render_zero_touch/proxy_network.rs"]
mod proxy_network;

use anyhow::{Context, Result};
use hl_core::{BuildMode, Exposure, RouteConfig, SourceType, StackConfig, VolumeMapping};
use hl_docker::write_stack_compose;
use homelab_tests::TestEnv;
use serde_yaml_ng::Value;

fn stack_config(source_type: SourceType) -> StackConfig {
    StackConfig {
        source_type,
        repo: None,
        branch: None,
        preset: None,
        image: None,
        build_mode: BuildMode::Local,
        auto_deploy: false,
        bypass_under_attack: false,
        secrets: Vec::new(),
        volumes: vec![VolumeMapping {
            container_service: "web".to_owned(),
            container_path: "/app/data".to_owned(),
            host_subpath: "data".to_owned(),
            uid: None,
            gid: None,
        }],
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
    }
}

fn parse(yaml: &str) -> Result<Value> {
    serde_yaml_ng::from_str(yaml).context("generated YAML must parse")
}

#[test]
fn override_renders_init_perms_services_and_dependencies() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut stack = stack_config(SourceType::Git);
    stack.repo = Some("https://example.com/web.git".to_owned());
    stack.volumes = vec![
        VolumeMapping {
            container_service: "web".to_owned(),
            container_path: "/app/data".to_owned(),
            host_subpath: "data".to_owned(),
            uid: Some(1000),
            gid: Some(1000),
        },
        VolumeMapping {
            container_service: "api".to_owned(),
            container_path: "/api/data".to_owned(),
            host_subpath: "api".to_owned(),
            uid: Some(1001),
            gid: None,
        },
        VolumeMapping {
            container_service: "worker".to_owned(),
            container_path: "/worker/data".to_owned(),
            host_subpath: "worker".to_owned(),
            uid: None,
            gid: Some(1002),
        },
    ];

    let source_dir = layout.stack_source_dir("user_app");
    std::fs::create_dir_all(&source_dir)?;
    std::fs::write(source_dir.join("docker-compose.yml"), "services: {}\n")?;

    let artifact = write_stack_compose(layout, "user_app", &stack)?;
    let document = parse(&artifact.yaml)?;
    let services = &document["services"];

    assert_eq!(services["web"]["user"].as_str(), Some("1000:1000"));
    assert_eq!(services["api"]["user"].as_str(), Some("1001"));
    assert!(services["worker"].get("user").is_none());

    assert_eq!(
        services["init-perms-web"]["image"].as_str(),
        Some("alpine:3")
    );
    assert_eq!(services["init-perms-web"]["restart"].as_str(), Some("no"));
    assert_eq!(
        services["web"]["depends_on"]["init-perms-web"]["condition"].as_str(),
        Some("service_completed_successfully")
    );
    assert_eq!(
        services["api"]["depends_on"]["init-perms-api"]["condition"].as_str(),
        Some("service_completed_successfully")
    );
    let script = services["init-perms-api"]["entrypoint"][2]
        .as_str()
        .unwrap_or_default();
    assert!(
        script.contains("chown -R 1001 /api/data"),
        "unexpected init script: {script}"
    );
    assert!(services.get("init-perms-worker").is_none());
    Ok(())
}

#[test]
fn override_injects_nextcloud_proxy_env_from_preset_templates() -> Result<()> {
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

    let mut stack = stack_config(SourceType::Git);
    stack.repo = Some("https://example.com/nextcloud.git".to_owned());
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

    let source_dir = layout.stack_source_dir("files");
    std::fs::create_dir_all(&source_dir)?;
    std::fs::write(source_dir.join("docker-compose.yml"), "services: {}\n")?;

    let artifact = write_stack_compose(layout, "files", &stack)?;
    let document = parse(&artifact.yaml)?;
    let environment = &document["services"]["nextcloud"]["environment"];
    assert_eq!(
        environment["NEXTCLOUD_TRUSTED_DOMAINS"].as_str(),
        Some("files.example.com")
    );
    assert_eq!(environment["OVERWRITEPROTOCOL"].as_str(), Some("https"));
    assert_eq!(
        environment["OVERWRITECLIURL"].as_str(),
        Some("https://files.example.com")
    );
    assert_eq!(
        environment["TRUSTED_PROXIES"].as_str(),
        Some("172.16.0.0/12")
    );
    Ok(())
}
