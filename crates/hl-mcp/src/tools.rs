//! MCP tool catalog and read-only tool handlers.

use std::collections::BTreeSet;

use hl_core::{DEFAULT_LOG_LINES, Exposure, MAX_LOG_LINES, Manifest};
use hl_log::{LogFilter, Severity, parse_log_line};
use hl_secrets::load_vault;
use hl_secrets::totp::TOTP_DIGITS;
use homelab_d::DaemonState;
use serde_json::{Value, json};

use crate::error::{McpError, McpResult};
use crate::identity::load_identity;
use crate::server::McpServer;

/// Returns the MCP `tools/list` payload with schemas for every tool.
#[must_use]
pub fn list_tools() -> Value {
    json!({"tools": [
        tool("list_stacks", "List managed stacks, secret key names, and latest deployments",
             json!({"type": "object", "properties": {}})),
        tool("inspect_routes", "Inspect domains, path prefixes, and exposure routing rules",
             json!({"type": "object", "properties": {}})),
        tool("get_container_stats", "Read live container health, CPU, and memory usage",
             json!({"type": "object", "properties": {
                 "stack": {"type": "string", "description": "Optional stack filter"}
             }})),
        tool("tail_logs", "Tail recent stack logs with severity and regex filtering",
             json!({"type": "object", "properties": {
                 "stack": {"type": "string"},
                 "lines": {"type": "integer", "minimum": 1, "maximum": MAX_LOG_LINES},
                 "severity": {"type": "string", "enum": ["trace", "debug", "info", "warn", "error"]},
                 "regex": {"type": "string"}
             }})),
        tool("reconcile_stack", "Reconcile one stack after TOTP verification",
             json!({"type": "object", "required": ["stack", "totp_code"], "properties": {
                 "stack": {"type": "string"},
                 "totp_code": {"type": "string", "description": format!("Current {TOTP_DIGITS}-digit TOTP code")}
             }})),
        tool("trigger_backup", "Trigger a backup pass after TOTP verification",
             json!({"type": "object", "required": ["totp_code"], "properties": {
                 "totp_code": {"type": "string", "description": format!("Current {TOTP_DIGITS}-digit TOTP code")}
             }}))
    ]})
}

fn tool(name: &str, description: &str, input_schema: Value) -> Value {
    json!({"name": name, "description": description, "inputSchema": input_schema})
}

/// Dispatches one `tools/call` request to its handler.
pub(crate) fn call(server: &McpServer, name: &str, args: &Value) -> McpResult<Value> {
    match name {
        "list_stacks" => list_stacks(server),
        "inspect_routes" => inspect_routes(server),
        "get_container_stats" => container_stats(server, args),
        "tail_logs" => tail_logs(server, args),
        "reconcile_stack" => crate::actions::reconcile_stack(server, args),
        "trigger_backup" => crate::actions::trigger_backup(server, args),
        other => Err(McpError::UnknownTool(other.to_owned())),
    }
}

fn list_stacks(server: &McpServer) -> McpResult<Value> {
    let state = DaemonState::load(&server.layout)?;
    let vault = load_identity(&server.layout)
        .ok()
        .and_then(|identity| load_vault(&server.layout, &identity).ok());

    let mut stacks = Vec::new();
    for (name, stack) in &server.manifest.stacks {
        let mut keys: BTreeSet<String> = stack.secrets.iter().cloned().collect();
        if let Some(values) = vault.as_ref().and_then(|data| data.stack_values(name)) {
            keys.extend(values.keys().cloned());
        }
        let latest = state.current(name).map(|record| {
            json!({
                "image": record.image,
                "digest": record.digest,
                "timestamp": record.timestamp
            })
        });
        stacks.push(json!({
            "name": name,
            "source_type": source_type(stack.source_type),
            "build_mode": build_mode(stack.build_mode),
            "auto_deploy": stack.auto_deploy,
            "secret_keys": keys.into_iter().collect::<Vec<_>>(),
            "latest_deployment": latest
        }));
    }
    Ok(json!({"stacks": stacks}))
}

fn inspect_routes(server: &McpServer) -> McpResult<Value> {
    let manifest: &Manifest = &server.manifest;
    let mut routes = Vec::new();
    for (name, stack) in &manifest.stacks {
        for route in &stack.routes {
            let domain = if route.subdomain.trim().is_empty() {
                manifest.node.domain.clone()
            } else {
                format!("{}.{}", route.subdomain, manifest.node.domain)
            };
            routes.push(json!({
                "stack": name,
                "subdomain": route.subdomain,
                "domain": domain,
                "path_prefix": route.path_prefix,
                "exposure": exposure_name(route.exposure),
                "service": route.service,
                "port": route.port,
                "traefik_entrypoint": entrypoint(route.exposure),
                "cloudflare_managed": matches!(route.exposure, Exposure::Public | Exposure::ZeroTrust)
            }));
        }
    }
    Ok(json!({"routes": routes}))
}

fn container_stats(server: &McpServer, args: &Value) -> McpResult<Value> {
    let stacks = match optional_string(args, "stack")? {
        Some(stack) => {
            require_stack(server, &stack)?;
            vec![stack]
        }
        None => Vec::new(),
    };
    let stats = server.stats.stats(&stacks)?;
    Ok(json!({"containers": stats}))
}

fn tail_logs(server: &McpServer, args: &Value) -> McpResult<Value> {
    let stack = optional_string(args, "stack")?;
    if let Some(name) = stack.as_deref() {
        require_stack(server, name)?;
    }
    let lines = optional_usize(args, "lines")?
        .unwrap_or(DEFAULT_LOG_LINES)
        .clamp(1, MAX_LOG_LINES);
    let severity = match optional_string(args, "severity")? {
        Some(raw) => Severity::parse(&raw)
            .ok_or_else(|| McpError::InvalidArguments(format!("unknown severity '{raw}'")))?,
        None => Severity::Info,
    };
    let mut filter = LogFilter::new(severity);
    if let Some(pattern) = optional_string(args, "regex")? {
        filter = filter.with_pattern(&pattern)?;
    }
    if let Some(name) = &stack {
        filter.set_stacks([name.clone()]);
    }

    let recent = server.logs.recent(stack.as_deref(), lines)?;
    let mut entries = Vec::new();
    for (stack_name, raw) in recent {
        let entry = parse_log_line(&stack_name, &raw);
        if filter.matches(&entry) {
            entries.push(json!({
                "stack": entry.stack,
                "timestamp": entry.timestamp,
                "severity": entry.severity.label(),
                "message": entry.message
            }));
        }
    }
    Ok(json!({"count": entries.len(), "entries": entries}))
}

fn optional_string(args: &Value, key: &str) -> McpResult<Option<String>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(McpError::InvalidArguments(format!(
            "'{key}' must be a string"
        ))),
    }
}

fn optional_usize(args: &Value, key: &str) -> McpResult<Option<usize>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number
            .as_u64()
            .map(|value| Some(value as usize))
            .ok_or_else(|| McpError::InvalidArguments(format!("'{key}' must be positive"))),
        Some(_) => Err(McpError::InvalidArguments(format!(
            "'{key}' must be an integer"
        ))),
    }
}

fn require_stack(server: &McpServer, stack: &str) -> McpResult<()> {
    if server.manifest.stacks.contains_key(stack) {
        Ok(())
    } else {
        Err(McpError::UnknownStack(stack.to_owned()))
    }
}

fn source_type(source: hl_core::SourceType) -> &'static str {
    match source {
        hl_core::SourceType::Git => "git",
        hl_core::SourceType::Preset => "preset",
        hl_core::SourceType::Image => "image",
    }
}

fn build_mode(mode: hl_core::BuildMode) -> &'static str {
    match mode {
        hl_core::BuildMode::Ghcr => "ghcr",
        hl_core::BuildMode::Local => "local",
        hl_core::BuildMode::Image => "image",
    }
}

fn exposure_name(exposure: Exposure) -> &'static str {
    match exposure {
        Exposure::Public => "public",
        Exposure::ZeroTrust => "zero-trust",
        Exposure::Tailscale => "tailscale",
        Exposure::Internal => "internal",
    }
}

fn entrypoint(exposure: Exposure) -> &'static str {
    match exposure {
        Exposure::Public | Exposure::ZeroTrust => "websecure",
        Exposure::Tailscale => "tailscale",
        Exposure::Internal => "internal",
    }
}
