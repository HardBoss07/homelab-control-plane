use anyhow::Result;
use hl_mcp::{McpServer, PROTOCOL_VERSION};
use homelab_tests::TestEnv;
use serde_json::{Value, json};

use crate::common::manifest;

fn response(server: &McpServer, request: Value) -> Value {
    server.handle_request(&request).unwrap_or(Value::Null)
}

#[test]
fn initialize_ping_list_and_notifications_follow_mcp() -> Result<()> {
    let env = TestEnv::new()?;
    let server = McpServer::new(env.layout().clone(), manifest())?;

    let init = response(
        &server,
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}),
    );
    assert_eq!(
        init.pointer("/result/protocolVersion")
            .and_then(Value::as_str),
        Some(PROTOCOL_VERSION)
    );
    assert!(init.pointer("/result/capabilities/tools").is_some());

    let notification =
        server.handle_request(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    assert!(notification.is_none());

    let list = response(
        &server,
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
    );
    let tools = list
        .pointer("/result/tools")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let names: Vec<&str> = tools
        .iter()
        .filter_map(|tool| tool.get("name").and_then(Value::as_str))
        .collect();
    for expected in [
        "list_stacks",
        "inspect_routes",
        "get_container_stats",
        "tail_logs",
        "reconcile_stack",
        "trigger_backup",
    ] {
        assert!(names.contains(&expected), "missing tool {expected}");
    }

    let ping = response(
        &server,
        json!({"jsonrpc": "2.0", "id": 3, "method": "ping"}),
    );
    assert!(ping.get("result").is_some());

    let unknown = response(
        &server,
        json!({"jsonrpc": "2.0", "id": 4, "method": "not-a-method"}),
    );
    assert!(unknown.get("error").is_some());
    Ok(())
}
