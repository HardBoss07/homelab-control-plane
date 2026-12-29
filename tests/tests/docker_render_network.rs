//! Network topology regressions for rendered Compose files.
//!
//! Every rendered service joins the per-stack internal network, only routed
//! services join the shared proxy network, and app services are gated on
//! healthy database companions through `depends_on`.

use anyhow::{Context, Result};
use hl_core::{BuildMode, Exposure, RouteConfig, SourceType, StackConfig, VolumeMapping};
use hl_docker::{ComposeStrategy, PROXY_NETWORK, render_compose_yaml, write_stack_compose};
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
        volumes: Vec::new(),
        routes: Vec::new(),
        backup: None,
        update: Default::default(),
    }
}

fn parse(yaml: &str) -> Result<Value> {
    serde_yaml_ng::from_str(yaml).context("generated YAML must parse")
}

fn route(service: &str, subdomain: &str) -> RouteConfig {
    RouteConfig {
        subdomain: subdomain.to_owned(),
        path_prefix: None,
        priority: None,
        exposure: Exposure::Public,
        service: service.to_owned(),
        port: 80,
    }
}

fn volume(service: &str, path: &str) -> VolumeMapping {
    VolumeMapping {
        container_service: service.to_owned(),
        container_path: path.to_owned(),
        host_subpath: path.trim_start_matches('/').to_owned(),
        uid: None,
        gid: None,
    }
}

#[test]
fn standalone_preset_gates_app_on_healthy_database() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    std::fs::create_dir_all(layout.presets_dir())?;
    std::fs::write(
        layout.presets_dir().join("pgapp.toml"),
        r#"
name = "pgapp"
image = "example/web:1"
ports = [80]
volumes = [
  { host_subpath = "data", container_path = "/data" },
  { service = "pgapp_db", host_subpath = "db", container_path = "/var/lib/postgresql/data", image = "postgres:16-alpine" },
]
"#,
    )?;

    let mut stack = stack_config(SourceType::Preset);
    stack.preset = Some("pgapp".to_owned());
    stack.volumes = vec![
        volume("pgapp", "/data"),
        volume("pgapp_db", "/var/lib/postgresql/data"),
    ];
    stack.routes = vec![route("pgapp", "app")];

    let artifact = write_stack_compose(layout, "pgapp", &stack)?;
    let document = parse(&artifact.yaml)?;
    let services = &document["services"];

    let web = &services["pgapp"];
    assert_eq!(
        web["networks"].as_sequence().map(Vec::len),
        Some(2),
        "routed services must join the proxy and per-stack networks"
    );
    assert_eq!(web["networks"][0].as_str(), Some(PROXY_NETWORK));
    assert_eq!(web["networks"][1].as_str(), Some("pgapp-internal"));

    let db = &services["pgapp_db"];
    assert_eq!(
        db["networks"].as_sequence().map(Vec::len),
        Some(1),
        "database services must join only the per-stack network"
    );
    assert_eq!(db["networks"][0].as_str(), Some("pgapp-internal"));

    assert_eq!(
        web["depends_on"]["pgapp_db"]["condition"].as_str(),
        Some("service_healthy"),
        "app services must wait for a healthy database"
    );
    assert!(
        db.get("depends_on").is_none(),
        "a database must not depend on itself"
    );

    let test = db["healthcheck"]["test"][1].as_str().unwrap_or_default();
    assert!(
        test.starts_with("pg_isready -U "),
        "pg_isready must select the configured user: {test}"
    );
    assert!(
        !test.to_ascii_uppercase().contains("PASSWORD"),
        "healthcheck argv must never carry a password: {test}"
    );
    assert_eq!(db["healthcheck"]["start_period"].as_str(), Some("60s"));

    assert!(document["networks"]["pgapp-internal"].is_mapping());
    assert_eq!(
        document["networks"][PROXY_NETWORK]["external"],
        Value::Bool(true)
    );
    Ok(())
}

#[test]
fn standalone_engine_without_probe_joins_network_without_gating() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    std::fs::create_dir_all(layout.presets_dir())?;
    std::fs::write(
        layout.presets_dir().join("mysqlapp.toml"),
        r#"
name = "mysqlapp"
image = "example/web:1"
ports = [80]
volumes = [
  { host_subpath = "data", container_path = "/data" },
  { service = "mysqlapp_db", host_subpath = "db", container_path = "/var/lib/mysql", image = "mysql:8" },
]
"#,
    )?;

    let mut stack = stack_config(SourceType::Preset);
    stack.preset = Some("mysqlapp".to_owned());
    stack.volumes = vec![
        volume("mysqlapp", "/data"),
        volume("mysqlapp_db", "/var/lib/mysql"),
    ];
    stack.routes = vec![route("mysqlapp", "app")];

    let artifact = write_stack_compose(layout, "mysqlapp", &stack)?;
    let document = parse(&artifact.yaml)?;
    let services = &document["services"];

    assert!(
        services["mysqlapp_db"].get("healthcheck").is_none(),
        "engines without a password-free probe must not render a healthcheck"
    );
    assert!(
        services["mysqlapp"].get("depends_on").is_none(),
        "service_healthy gating requires a working healthcheck"
    );
    assert_eq!(
        services["mysqlapp_db"]["networks"][0].as_str(),
        Some("mysqlapp-internal")
    );
    assert_eq!(
        services["mysqlapp_db"]["networks"]
            .as_sequence()
            .map(Vec::len),
        Some(1)
    );
    Ok(())
}

#[test]
fn single_service_stack_renders_internal_network() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();

    let mut stack = stack_config(SourceType::Image);
    stack.build_mode = BuildMode::Image;
    stack.image = Some("ghcr.io/example/web:1.2.3".to_owned());
    stack.routes = vec![route("solo_web", "solo")];

    let (strategy, yaml) = render_compose_yaml(layout, "solo_app", &stack)?;
    assert_eq!(strategy, ComposeStrategy::Standalone);
    let document = parse(&yaml)?;

    assert_eq!(
        document["services"]["solo_web"]["networks"]
            .as_sequence()
            .map(Vec::len),
        Some(2)
    );
    assert_eq!(
        document["services"]["solo_web"]["networks"][0].as_str(),
        Some(PROXY_NETWORK)
    );
    assert_eq!(
        document["services"]["solo_web"]["networks"][1].as_str(),
        Some("solo_app-internal")
    );
    assert!(document["networks"]["solo_app-internal"].is_mapping());
    assert!(document["services"]["solo_web"].get("depends_on").is_none());
    Ok(())
}

#[test]
fn core_ingress_stack_name_renders_cleanly() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();

    let mut stack = stack_config(SourceType::Image);
    stack.build_mode = BuildMode::Image;
    stack.image = Some("ghcr.io/example/web:1.2.3".to_owned());
    stack.routes = vec![route("traefik", "edge")];

    let (strategy, yaml) = render_compose_yaml(layout, "core-ingress", &stack)?;
    assert_eq!(strategy, ComposeStrategy::Standalone);
    let document = parse(&yaml)?;

    assert!(
        hl_core::validation::validate_network_name("core-ingress-internal").is_ok(),
        "the per-stack network name must stay a valid Docker network name"
    );
    assert_eq!(
        document["services"]["traefik"]["networks"][1].as_str(),
        Some("core-ingress-internal")
    );
    assert!(document["networks"]["core-ingress-internal"].is_mapping());
    Ok(())
}
