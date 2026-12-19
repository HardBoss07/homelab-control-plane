use std::sync::Arc;

use anyhow::Result;
use hl_mcp::{ContainerStat, FileLogProvider, McpServer, REDACTED, Redactor, StaticStatsProvider};
use homelab_tests::TestEnv;
use serde_json::json;

use crate::common::{
    ADMIN_SECRET, DATABASE_SECRET, JWT_SECRET, call_tool, manifest, setup_environment,
    tool_is_error, tool_text, write_logs,
};

fn server(env: &TestEnv) -> Result<McpServer> {
    let stats = StaticStatsProvider::new(vec![ContainerStat {
        stack: "web_app".to_owned(),
        container: "web_app-web-1".to_owned(),
        status: "running".to_owned(),
        health: Some("healthy".to_owned()),
        cpu_percent: 12.5,
        memory_bytes: 67_108_864,
    }]);
    Ok(McpServer::new(env.layout().clone(), manifest())?
        .with_stats(Arc::new(stats))
        .with_logs(Arc::new(FileLogProvider::for_layout(env.layout()))))
}

#[test]
fn read_tools_never_leak_env_vault_or_identity_secrets() -> Result<()> {
    let env = TestEnv::new()?;
    let (identity, _seed) = setup_environment(&env)?;
    let server = server(&env)?;

    let identity_key = identity.secret_key().to_string();
    write_logs(
        env.layout(),
        &[
            &format!("2026-01-01T00:00:00Z INFO db {DATABASE_SECRET}"),
            &format!("2026-01-01T00:00:01Z WARN jwt {JWT_SECRET} admin {ADMIN_SECRET}"),
            &format!("2026-01-01T00:00:02Z ERROR identity {identity_key}"),
        ],
    )?;

    let stacks = call_tool(&server, "list_stacks", json!({}));
    let stacks_text = tool_text(&stacks);
    assert!(!tool_is_error(&stacks));
    assert!(stacks_text.contains("DATABASE_URL"));
    assert!(stacks_text.contains("JWT_SECRET"));
    assert!(!stacks_text.contains(DATABASE_SECRET));
    assert!(!stacks_text.contains(JWT_SECRET));
    assert!(!stacks_text.contains(ADMIN_SECRET));

    let routes = call_tool(&server, "inspect_routes", json!({}));
    let routes_text = tool_text(&routes);
    assert!(routes_text.contains("app.example.com"));
    assert!(routes_text.contains("websecure"));
    assert!(routes_text.contains("tailscale"));

    let stats = call_tool(&server, "get_container_stats", json!({"stack": "web_app"}));
    let stats_text = tool_text(&stats);
    assert!(stats_text.contains("web_app-web-1"));
    assert!(stats_text.contains("12.5"));
    assert!(stats_text.contains("67108864"));

    let logs = call_tool(
        &server,
        "tail_logs",
        json!({"lines": 20, "severity": "info"}),
    );
    let logs_text = tool_text(&logs);
    assert!(!tool_is_error(&logs));
    assert!(logs_text.contains(REDACTED));
    for secret in [
        DATABASE_SECRET,
        JWT_SECRET,
        ADMIN_SECRET,
        identity_key.as_str(),
    ] {
        assert!(!logs_text.contains(secret), "leaked secret: {secret}");
    }
    Ok(())
}

#[test]
fn armored_vault_content_and_error_strings_are_redacted() -> Result<()> {
    let env = TestEnv::new()?;
    setup_environment(&env)?;
    let server = server(&env)?;
    let vault_text = std::fs::read_to_string(env.layout().vault_path())?;
    assert!(vault_text.contains("BEGIN AGE ENCRYPTED FILE"));

    let response = call_tool(&server, vault_text.trim(), json!({}));
    assert!(tool_is_error(&response));
    let text = tool_text(&response);
    assert!(text.contains(REDACTED));
    assert!(!text.contains("BEGIN AGE ENCRYPTED FILE"));
    assert!(!text.contains(ADMIN_SECRET));
    Ok(())
}

// N-06 regression: the redactor must register secrets from the materialized
// scoped env files under runtime_env_dir(), even when no vault or identity
// exists, because that directory is where deploys write <stack>.env.
#[test]
fn scoped_env_files_under_runtime_env_dir_register_secrets() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    std::fs::create_dir_all(layout.runtime_env_dir())?;
    std::fs::write(
        layout.stack_env_file("media"),
        "STORAGE_KEY=runtime-only-storage-token\n",
    )?;
    // A non-env file in the same directory must not register its contents.
    std::fs::write(
        layout.runtime_env_dir().join("notes.txt"),
        "STORAGE_KEY=plain-file-token\n",
    )?;

    let redactor = Redactor::load(layout);
    assert_eq!(
        redactor.secret_count(),
        1,
        "only the *.env file may register a secret"
    );

    let output = redactor.redact("dump: runtime-only-storage-token");
    assert!(
        output.contains(REDACTED),
        "the scoped env secret must be redacted: {output}"
    );
    assert!(!output.contains("runtime-only-storage-token"));

    let kept = redactor.redact("dump: plain-file-token");
    assert!(
        kept.contains("plain-file-token"),
        "non-env files must not register secrets: {kept}"
    );
    Ok(())
}

// Edge cases for the env line parser: quoted values register both the quoted
// literal and the bare value, while comment lines and empty values register
// nothing.
#[test]
fn quoted_env_values_register_bare_and_quoted_forms() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    std::fs::create_dir_all(layout.runtime_env_dir())?;
    std::fs::write(
        layout.stack_env_file("web_app"),
        "API_TOKEN=\"quoted-runtime-token\"\nBARE_TOKEN=bare-runtime-token\n# comment line\nEMPTY_VALUE=\n",
    )?;

    let redactor = Redactor::load(layout);
    assert_eq!(
        redactor.secret_count(),
        3,
        "the quoted value registers both forms and the bare value registers one"
    );

    let bare = redactor.redact("ctx bare-runtime-token");
    assert!(
        !bare.contains("bare-runtime-token"),
        "the bare value must be masked: {bare}"
    );

    let quoted = redactor.redact("ctx \"quoted-runtime-token\"");
    assert!(
        !quoted.contains("quoted-runtime-token"),
        "the quoted and bare forms must both be masked: {quoted}"
    );
    Ok(())
}

// A host without any materialized env files must still get a working
// redactor with pattern based masking.
#[test]
fn redactor_tolerates_missing_runtime_env_directory() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    assert!(
        !layout.runtime_env_dir().exists(),
        "a fresh TestEnv must not materialize the runtime env directory"
    );

    let redactor = Redactor::load(layout);
    assert_eq!(redactor.secret_count(), 0);

    let output = redactor
        .redact("-----BEGIN AGE ENCRYPTED FILE-----\nciphertext\n-----END AGE ENCRYPTED FILE-----");
    assert!(output.contains(REDACTED));
    assert!(!output.contains("ciphertext"));
    Ok(())
}
