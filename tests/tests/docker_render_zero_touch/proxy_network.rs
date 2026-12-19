//! Regression coverage for `node.proxy_network` wiring into Compose rendering.

use anyhow::{Context, Result};
use hl_core::{BuildMode, SourceType, StackConfig};
use hl_docker::{ComposeStrategy, PROXY_NETWORK, render_compose_yaml, write_stack_compose};
use homelab_tests::TestEnv;
use serde_yaml_ng::Value;

use super::stack_config;

fn parse(yaml: &str) -> Result<Value> {
    serde_yaml_ng::from_str(yaml).context("generated YAML must parse")
}

#[test]
fn manifest_proxy_network_override_reaches_rendered_compose() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    std::fs::write(
        layout.manifest_path(),
        r#"[node]
name = "node-01"
domain = "example.com"
tailscale_ip = "100.64.0.10"
proxy_network = "custom-net"

[ingress]
provider = "cloudflare"
cf_api_token_key = "CF_API_TOKEN"
cf_account_id_key = "CF_ACCOUNT_ID"
cf_zone_id_key = "CF_ZONE_ID"
cf_tunnel_id_key = "CF_TUNNEL_ID"
"#,
    )?;

    let mut override_stack = stack_config(SourceType::Git);
    override_stack.repo = Some("https://example.com/web.git".to_owned());
    let source_dir = layout.stack_source_dir("custom_app");
    std::fs::create_dir_all(&source_dir)?;
    std::fs::write(source_dir.join("docker-compose.yml"), "services: {}\n")?;

    let artifact = write_stack_compose(layout, "custom_app", &override_stack)?;
    assert_eq!(artifact.strategy, ComposeStrategy::Override);
    let document = parse(&artifact.yaml)?;
    assert!(
        document["services"]["web"]["networks"]["custom-net"].is_mapping(),
        "override must attach routed services to the manifest proxy network"
    );
    assert_eq!(
        document["networks"]["custom-net"]["external"],
        Value::Bool(true)
    );
    assert!(
        document["services"]["web"]["networks"]
            .get(PROXY_NETWORK)
            .is_none()
    );
    assert!(document["networks"].get(PROXY_NETWORK).is_none());

    let mut standalone_stack = stack_config(SourceType::Image);
    standalone_stack.build_mode = BuildMode::Image;
    standalone_stack.image = Some("ghcr.io/example/web:1.2.3".to_owned());
    let (strategy, yaml) = render_compose_yaml(layout, "custom_img", &standalone_stack)?;
    assert_eq!(strategy, ComposeStrategy::Standalone);
    let document = parse(&yaml)?;
    assert_eq!(
        document["services"]["web"]["networks"][0].as_str(),
        Some("custom-net")
    );
    assert_eq!(
        document["networks"]["custom-net"]["external"],
        Value::Bool(true)
    );
    assert!(document["networks"].get(PROXY_NETWORK).is_none());
    Ok(())
}

fn standalone_image_stack() -> StackConfig {
    let mut stack = stack_config(SourceType::Image);
    stack.build_mode = BuildMode::Image;
    stack.image = Some("ghcr.io/example/web:1.2.3".to_owned());
    stack
}

#[test]
fn missing_manifest_falls_back_to_default_proxy_network() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    assert!(
        !layout.manifest_path().exists(),
        "the fixture must start without a manifest"
    );

    let (strategy, yaml) =
        render_compose_yaml(layout, "no_manifest_img", &standalone_image_stack())?;
    assert_eq!(strategy, ComposeStrategy::Standalone);
    let document = parse(&yaml)?;
    assert_eq!(
        document["services"]["web"]["networks"][0].as_str(),
        Some(PROXY_NETWORK),
        "a missing manifest must not block proxy network wiring"
    );
    assert_eq!(
        document["networks"][PROXY_NETWORK]["external"],
        Value::Bool(true)
    );

    let mut override_stack = stack_config(SourceType::Git);
    override_stack.repo = Some("https://example.com/web.git".to_owned());
    let source_dir = layout.stack_source_dir("no_manifest_git");
    std::fs::create_dir_all(&source_dir)?;
    std::fs::write(source_dir.join("docker-compose.yml"), "services: {}\n")?;
    let artifact = write_stack_compose(layout, "no_manifest_git", &override_stack)?;
    assert_eq!(artifact.strategy, ComposeStrategy::Override);
    let document = parse(&artifact.yaml)?;
    assert!(
        document["services"]["web"]["networks"][PROXY_NETWORK].is_mapping(),
        "the override must attach the default proxy network without a manifest"
    );
    assert_eq!(
        document["networks"][PROXY_NETWORK]["external"],
        Value::Bool(true)
    );
    Ok(())
}

#[test]
fn unparseable_manifest_falls_back_to_default_proxy_network() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    std::fs::write(layout.manifest_path(), "this is not a valid manifest [[[")?;

    let (strategy, yaml) =
        render_compose_yaml(layout, "broken_manifest", &standalone_image_stack())?;
    assert_eq!(strategy, ComposeStrategy::Standalone);
    let document = parse(&yaml)?;
    assert_eq!(
        document["services"]["web"]["networks"][0].as_str(),
        Some(PROXY_NETWORK),
        "an unparseable manifest must fall back to the default proxy network"
    );
    assert_eq!(
        document["networks"][PROXY_NETWORK]["external"],
        Value::Bool(true)
    );
    Ok(())
}
