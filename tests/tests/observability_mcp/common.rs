use std::collections::BTreeMap;

use anyhow::Result;
use hl_core::{
    BuildMode, Exposure, IngressConfig, Manifest, NodeConfig, PathLayout, RouteConfig, SourceType,
    StackConfig, atomic_write_secret,
};
use hl_mcp::McpServer;
use hl_secrets::{TotpSeed, VaultData, VaultIdentity, save_vault, store_totp};
use homelab_tests::TestEnv;
use serde_json::{Value, json};

pub const DATABASE_SECRET: &str = "postgres://dbuser:dbpass@db/app";
pub const JWT_SECRET: &str = "jwt-super-secret";
pub const ADMIN_SECRET: &str = "cf-admin-token";

pub fn manifest() -> Manifest {
    let mut stacks = BTreeMap::new();
    stacks.insert(
        "web_app".to_owned(),
        StackConfig {
            source_type: SourceType::Git,
            repo: Some("https://github.com/owner/web-app.git".to_owned()),
            branch: Some("main".to_owned()),
            preset: None,
            image: Some("ghcr.io/owner/web-app:latest".to_owned()),
            build_mode: BuildMode::Ghcr,
            auto_deploy: true,
            bypass_under_attack: false,
            secrets: vec!["DATABASE_URL".to_owned(), "JWT_SECRET".to_owned()],
            volumes: Vec::new(),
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
                    subdomain: "admin".to_owned(),
                    path_prefix: Some("/admin".to_owned()),
                    priority: None,
                    exposure: Exposure::Tailscale,
                    service: "web".to_owned(),
                    port: 8080,
                },
            ],
            backup: None,
            update: Default::default(),
        },
    );

    Manifest {
        node: NodeConfig {
            name: "testnode".to_owned(),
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
            admin_subdomain: "control".into(),
            reconcile_interval_secs: 60,
            access_emails: Vec::new(),
        },
        backup: None,
        stacks,
    }
}

pub fn setup_environment(env: &TestEnv) -> Result<(VaultIdentity, TotpSeed)> {
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    let identity_path = layout.secrets_dir().join("identity.key");
    atomic_write_secret(&identity_path, identity.secret_key().as_bytes())?;

    let mut vault = VaultData::new();
    vault.set_admin("CF_API_TOKEN", ADMIN_SECRET);
    vault.set_stack_secret("web_app", "DATABASE_URL", DATABASE_SECRET);
    vault.set_stack_secret("web_app", "JWT_SECRET", JWT_SECRET);
    save_vault(layout, &identity, &vault)?;

    let seed = TotpSeed::generate();
    store_totp(layout, &identity, &seed)?;

    let env_path = layout.runtime_env_dir().join("web_app.env");
    std::fs::create_dir_all(layout.runtime_env_dir())?;
    let contents = format!("DATABASE_URL={DATABASE_SECRET}\nJWT_SECRET={JWT_SECRET}\n");
    atomic_write_secret(&env_path, contents.as_bytes())?;
    Ok((identity, seed))
}

pub fn write_logs(layout: &PathLayout, lines: &[&str]) -> Result<()> {
    let directory = layout.runtime_dir().join("logs");
    std::fs::create_dir_all(&directory)?;
    std::fs::write(directory.join("web_app.log"), lines.join("\n"))?;
    Ok(())
}

pub fn call_tool(server: &McpServer, name: &str, arguments: Value) -> Value {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 7,
        "method": "tools/call",
        "params": {"name": name, "arguments": arguments}
    });
    server.handle_request(&request).unwrap_or(Value::Null)
}

pub fn tool_text(response: &Value) -> String {
    response
        .pointer("/result/content/0/text")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

pub fn tool_is_error(response: &Value) -> bool {
    response
        .pointer("/result/isError")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

pub fn buffer_text(buffer: &ratatui::buffer::Buffer) -> String {
    let width = buffer.area.width as usize;
    let mut output = String::new();
    for (index, cell) in buffer.content.iter().enumerate() {
        if width > 0 && index > 0 && index % width == 0 {
            output.push('\n');
        }
        output.push_str(cell.symbol());
    }
    output
}
