//! Compose override and standalone generation behavior.

use anyhow::{Context, Result};
use hl_core::{BuildMode, Exposure, RouteConfig, SourceType, StackConfig, VolumeMapping};
use hl_docker::{
    ComposeAction, ComposeStrategy, PROXY_NETWORK, env_file_path, host_path, invocation_for_stack,
    override_file_path, render_compose_yaml, source_compose_file, standalone_file_path,
    write_stack_compose,
};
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
        secrets: vec!["DATABASE_URL".to_owned()],
        volumes: vec![VolumeMapping {
            container_service: "web".to_owned(),
            container_path: "/app/data".to_owned(),
            host_subpath: "data".to_owned(),
            uid: None,
            gid: None,
        }],
        routes: vec![
            RouteConfig {
                subdomain: "app".to_owned(),
                path_prefix: None,
                priority: None,
                exposure: Exposure::Public,
                service: "web".to_owned(),
                port: 8080,
            },
            RouteConfig {
                subdomain: "api".to_owned(),
                path_prefix: None,
                priority: None,
                exposure: Exposure::Tailscale,
                service: "api".to_owned(),
                port: 9000,
            },
        ],
        backup: None,
        update: Default::default(),
    }
}

fn parse(yaml: &str) -> Result<Value> {
    serde_yaml_ng::from_str(yaml).context("generated YAML must parse")
}

#[test]
fn override_attaches_routes_volumes_and_scoped_env() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut stack = stack_config(SourceType::Git);
    stack.repo = Some("https://example.com/web.git".to_owned());

    let source_dir = layout.stack_source_dir("web_app");
    std::fs::create_dir_all(&source_dir)?;
    std::fs::write(source_dir.join("docker-compose.yml"), "services: {}\n")?;

    assert_eq!(
        source_compose_file(layout, "web_app").as_deref(),
        Some(source_dir.join("docker-compose.yml").as_path())
    );

    let artifact = write_stack_compose(layout, "web_app", &stack)?;
    assert_eq!(artifact.strategy, ComposeStrategy::Override);
    assert_eq!(artifact.path, override_file_path(layout, "web_app"));
    assert!(artifact.path.is_file());

    let document = parse(&artifact.yaml)?;
    let services = &document["services"];
    let web = &services["web"];
    assert!(web["networks"].is_mapping());
    assert!(web["networks"]["default"].is_mapping());
    assert!(web["networks"][PROXY_NETWORK].is_mapping());
    assert_eq!(
        web["env_file"][0].as_str(),
        Some(host_path(&env_file_path(layout, "web_app", "web")).as_str())
    );

    let expected_volume = format!(
        "{}:/app/data",
        host_path(&layout.stack_data_dir("web_app").join("data"))
    );
    assert_eq!(web["volumes"][0].as_str(), Some(expected_volume.as_str()));

    let api = &services["api"];
    assert!(api["networks"].is_mapping());
    assert!(api["networks"]["default"].is_mapping());
    assert!(api["networks"][PROXY_NETWORK].is_mapping());
    assert!(
        api.get("volumes").is_none(),
        "volume-free services must not gain volumes"
    );

    assert_eq!(
        document["networks"][PROXY_NETWORK]["external"],
        Value::Bool(true)
    );
    Ok(())
}

#[test]
fn standalone_renders_image_and_dockerfile_sources() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();

    let mut image_stack = stack_config(SourceType::Image);
    image_stack.build_mode = BuildMode::Image;
    image_stack.image = Some("ghcr.io/example/web:1.2.3".to_owned());

    let (strategy, yaml) = render_compose_yaml(layout, "image_app", &image_stack)?;
    assert_eq!(strategy, ComposeStrategy::Standalone);
    let document = parse(&yaml)?;
    assert_eq!(
        document["services"]["web"]["image"].as_str(),
        Some("ghcr.io/example/web:1.2.3")
    );
    assert!(document["services"]["web"].get("build").is_none());

    let mut local_stack = stack_config(SourceType::Git);
    local_stack.repo = Some("https://example.com/local.git".to_owned());
    let artifact = write_stack_compose(layout, "local_app", &local_stack)?;
    assert_eq!(artifact.strategy, ComposeStrategy::Standalone);
    assert_eq!(artifact.path, standalone_file_path(layout, "local_app"));

    let document = parse(&artifact.yaml)?;
    assert_eq!(
        document["services"]["web"]["build"]["context"].as_str(),
        Some(host_path(&layout.stack_source_dir("local_app")).as_str())
    );
    assert_eq!(
        document["services"]["web"]["restart"].as_str(),
        Some("unless-stopped")
    );
    Ok(())
}

#[test]
fn compose_invocations_layer_upstream_and_generated_files() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let source_dir = layout.stack_source_dir("web_app");
    std::fs::create_dir_all(&source_dir)?;
    let upstream = source_dir.join("compose.yml");
    std::fs::write(&upstream, "services: {}\n")?;

    let invocation = invocation_for_stack(layout, "web_app", false);
    let args = invocation.args(ComposeAction::Up);
    assert_eq!(
        args,
        vec![
            "compose".to_owned(),
            "--project-name".to_owned(),
            "web_app".to_owned(),
            "-f".to_owned(),
            upstream.display().to_string(),
            "-f".to_owned(),
            override_file_path(layout, "web_app").display().to_string(),
            "up".to_owned(),
            "-d".to_owned(),
            "--remove-orphans".to_owned(),
        ]
    );

    let standalone = invocation_for_stack(layout, "local_app", true);
    let args = standalone.args(ComposeAction::Down);
    assert!(
        args.contains(
            &standalone_file_path(layout, "local_app")
                .display()
                .to_string()
        )
    );
    assert_eq!(args.last().map(String::as_str), Some("--remove-orphans"));
    Ok(())
}

#[test]
fn override_emits_map_form_service_networks() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut stack = stack_config(SourceType::Git);
    stack.repo = Some("https://example.com/web.git".to_owned());

    let source_dir = layout.stack_source_dir("net_app");
    std::fs::create_dir_all(&source_dir)?;
    std::fs::write(source_dir.join("docker-compose.yml"), "services: {}\n")?;

    let artifact = write_stack_compose(layout, "net_app", &stack)?;
    let document = parse(&artifact.yaml)?;
    let networks = &document["services"]["web"]["networks"];

    assert!(
        networks.is_mapping(),
        "expected map-form networks: {networks:?}"
    );
    assert!(networks["default"].is_mapping());
    assert!(networks["proxy-net"].is_mapping());
    Ok(())
}

#[test]
fn override_keeps_companion_database_image_on_multi_service_stack() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut stack = stack_config(SourceType::Git);
    stack.repo = Some("https://example.com/web.git".to_owned());
    stack.image = Some("custom-web:1.0".to_owned());
    stack.routes.truncate(1);
    let source_dir = layout.stack_source_dir("blog");
    std::fs::create_dir_all(&source_dir)?;
    std::fs::write(
        source_dir.join("docker-compose.yml"),
        "services:\n  web:\n    build: .\n  db:\n    image: postgres:16\n",
    )?;
    let artifact = write_stack_compose(layout, "blog", &stack)?;
    let document = parse(&artifact.yaml)?;
    let web = &document["services"]["web"];
    let db = &document["services"]["db"];
    assert_eq!(web["image"].as_str(), Some("custom-web:1.0"));
    assert!(
        db.get("image").is_none(),
        "override must not replace the database image"
    );
    assert!(db["healthcheck"]["test"].is_sequence());
    assert_eq!(
        web["depends_on"]["db"]["condition"].as_str(),
        Some("service_healthy")
    );
    Ok(())
}
