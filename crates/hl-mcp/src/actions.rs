//! TOTP-gated mutating MCP tools with append-only audit records.

use homelab_d::{AuditEvent, AuditKind, AuditLogger, clock::now_unix};
use serde_json::{Value, json};

use crate::error::{McpError, McpResult};
use crate::identity::verify_totp;
use crate::server::McpServer;

/// Verifies TOTP, writes an audit event, then reconciles one stack.
pub(crate) fn reconcile_stack(server: &McpServer, args: &Value) -> McpResult<Value> {
    let stack = required_string(args, "stack")?;
    if !server.manifest.stacks.contains_key(&stack) {
        return Err(McpError::UnknownStack(stack));
    }
    let code = required_totp(args)?;
    verify_totp(&server.layout, &server.manifest, &code)?;

    let detail = format!("TOTP-verified reconcile of stack '{stack}'");
    audit(server, Some(stack.clone()), detail.clone())?;
    let outcome = server.actions.reconcile(&server.layout, &stack)?;

    Ok(json!({
        "action": "reconcile_stack",
        "stack": stack,
        "verified": true,
        "outcome": outcome
    }))
}

/// Verifies TOTP, writes an audit event, then triggers a backup pass.
pub(crate) fn trigger_backup(server: &McpServer, args: &Value) -> McpResult<Value> {
    let code = required_totp(args)?;
    verify_totp(&server.layout, &server.manifest, &code)?;

    audit(server, None, "TOTP-verified backup trigger".to_owned())?;
    let outcome = server.actions.backup(&server.layout)?;

    Ok(json!({
        "action": "trigger_backup",
        "verified": true,
        "outcome": outcome
    }))
}

fn audit(server: &McpServer, stack: Option<String>, detail: String) -> McpResult<()> {
    let event = AuditEvent {
        timestamp: now_unix(),
        kind: AuditKind::TotpAction,
        stack,
        actor: None,
        detail,
    };
    AuditLogger::for_layout(&server.layout).append(&event)?;
    Ok(())
}

fn required_string(args: &Value, key: &str) -> McpResult<String> {
    match args.get(key) {
        Some(Value::String(value)) if !value.trim().is_empty() => Ok(value.clone()),
        Some(Value::String(_)) | None | Some(Value::Null) => {
            Err(McpError::InvalidArguments(format!("'{key}' is required")))
        }
        Some(_) => Err(McpError::InvalidArguments(format!(
            "'{key}' must be a string"
        ))),
    }
}

fn required_totp(args: &Value) -> McpResult<String> {
    match args.get("totp_code") {
        None | Some(Value::Null) => Err(McpError::TotpRequired),
        Some(Value::String(code)) if !code.trim().is_empty() => Ok(code.clone()),
        Some(Value::String(_)) => Err(McpError::TotpRequired),
        Some(_) => Err(McpError::TotpRequired),
    }
}
