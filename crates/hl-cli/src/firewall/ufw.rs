//! Pure `ufw` status parsing and the exact rule commands the node needs.

use std::process::Command;

use anyhow::{Context, Result};
use hl_core::{TAILSCALE_CIDR, WEB_CONSOLE_PORT};

/// Tailscale mesh interface that carries operator console traffic.
pub const MESH_INTERFACE: &str = "tailscale0";
/// Docker bridge gateway that hosts the webhook listener.
pub const BRIDGE_GATEWAY: &str = "172.17.0.1";
/// Docker default address pool that covers bridge gateways.
pub const BRIDGE_POOL: &str = "172.16.0.0/12";
/// GitHub webhook listener port bound by `homelab-d`.
pub const WEBHOOK_PORT: u16 = 8787;

/// Exact `ufw` command that opens the Tailscale operator console port.
#[must_use]
pub fn console_rule() -> String {
    format!("ufw allow in on {MESH_INTERFACE} to any port {WEB_CONSOLE_PORT} proto tcp")
}

/// Exact `ufw` command that lets the Docker bridge reach the webhook listener.
#[must_use]
pub fn webhook_rule() -> String {
    format!("ufw allow from {BRIDGE_POOL} to {BRIDGE_GATEWAY} port {WEBHOOK_PORT} proto tcp")
}

/// Exact `ufw` command that lets the Docker bridge reach the internal console
/// listener Traefik proxies `control.<domain>` to.
#[must_use]
pub fn internal_console_rule() -> String {
    format!("ufw allow from {BRIDGE_POOL} to {BRIDGE_GATEWAY} port {WEB_CONSOLE_PORT} proto tcp")
}

/// Concise operator-facing summary of a managed rule: port, protocol, source,
/// and purpose. Unknown commands are returned unchanged.
#[must_use]
pub fn rule_summary(rule: &str) -> String {
    let trimmed = rule.trim().strip_prefix("sudo ").unwrap_or(rule.trim());
    if trimmed == console_rule() {
        format!(
            "port {WEB_CONSOLE_PORT}/tcp from {MESH_INTERFACE} ({TAILSCALE_CIDR}); \
             purpose: operator web console over Tailscale"
        )
    } else if trimmed == internal_console_rule() {
        format!(
            "port {WEB_CONSOLE_PORT}/tcp from {BRIDGE_POOL}; \
             purpose: Traefik to internal console listener"
        )
    } else if trimmed == webhook_rule() {
        format!(
            "port {WEBHOOK_PORT}/tcp from {BRIDGE_POOL}; \
             purpose: GitHub webhook listener via Docker bridge"
        )
    } else {
        trimmed.to_owned()
    }
}

/// Parsed `ufw status` snapshot used by the prerequisite check.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FirewallStatus {
    pub active: bool,
    pub rules: Vec<String>,
}

/// Parses `ufw status` stdout into active state and rule lines.
#[must_use]
pub fn parse_status(output: &str) -> FirewallStatus {
    let mut active = false;
    let mut rules = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(state) = trimmed.strip_prefix("Status:") {
            active = state.trim().eq_ignore_ascii_case("active");
            continue;
        }
        if trimmed.starts_with('-') || trimmed.starts_with("To ") || trimmed == "To" {
            continue;
        }
        rules.push(trimmed.to_owned());
    }
    FirewallStatus { active, rules }
}

/// Splits a rule line into the `To` and `From` tokens around an inbound
/// `ALLOW` or `ALLOW IN` action. Returns `None` for non-allow, outbound, or
/// routed (`ufw route allow`) rules.
fn allow_parts(rule: &str) -> Option<(Vec<&str>, Vec<&str>)> {
    let tokens: Vec<&str> = rule.split_whitespace().collect();
    let index = tokens
        .iter()
        .position(|token| token.eq_ignore_ascii_case("ALLOW"))?;
    let mut action_end = index + 1;
    if let Some(direction) = tokens.get(action_end) {
        // OUT and FWD actions are not inbound allow rules.
        if direction.eq_ignore_ascii_case("OUT") || direction.eq_ignore_ascii_case("FWD") {
            return None;
        }
        if direction.eq_ignore_ascii_case("IN") {
            action_end += 1;
        }
    }
    Some((
        tokens[..index].to_vec(),
        tokens.get(action_end..).unwrap_or(&[]).to_vec(),
    ))
}

fn mentions_port(tokens: &[&str], port: u16) -> bool {
    tokens.iter().any(|token| {
        let mut parts = token.split('/');
        let Some(base) = parts.next() else {
            return false;
        };
        if base.parse::<u16>().ok() != Some(port) {
            return false;
        }
        match parts.next() {
            None => true,
            Some(proto) => proto.eq_ignore_ascii_case("tcp") && parts.next().is_none(),
        }
    })
}

fn has_token(tokens: &[&str], expected: &str) -> bool {
    tokens.contains(&expected)
}

fn bridge_scoped(to: &[&str], from: &[&str]) -> bool {
    has_token(to, BRIDGE_GATEWAY)
        || has_token(from, BRIDGE_GATEWAY)
        || has_token(to, BRIDGE_POOL)
        || has_token(from, BRIDGE_POOL)
}

/// Returns true when the operator console port is already allowed.
#[must_use]
pub fn console_allowed(status: &FirewallStatus) -> bool {
    status.rules.iter().any(|rule| {
        let Some((to, from)) = allow_parts(rule) else {
            return false;
        };
        if !mentions_port(&to, WEB_CONSOLE_PORT) {
            return false;
        }
        let mesh = has_token(&to, MESH_INTERFACE) || has_token(&from, MESH_INTERFACE);
        if mesh {
            return true;
        }
        if bridge_scoped(&to, &from) {
            return false;
        }
        from.iter()
            .any(|token| token.eq_ignore_ascii_case("Anywhere"))
    })
}

fn bridge_port_allowed(status: &FirewallStatus, port: u16) -> bool {
    status.rules.iter().any(|rule| {
        let Some((to, from)) = allow_parts(rule) else {
            return false;
        };
        mentions_port(&to, port) && bridge_scoped(&to, &from)
    })
}

/// Returns true when the Docker bridge webhook listener is already allowed.
#[must_use]
pub fn webhook_allowed(status: &FirewallStatus) -> bool {
    bridge_port_allowed(status, WEBHOOK_PORT)
}

/// Returns true when the Docker bridge already reaches the internal console
/// listener Traefik proxies `control.<domain>` to.
#[must_use]
pub fn internal_console_allowed(status: &FirewallStatus) -> bool {
    bridge_port_allowed(status, WEB_CONSOLE_PORT)
}

/// Lists the `ufw` commands still missing for console and webhook access.
#[must_use]
pub fn missing_rules(status: &FirewallStatus) -> Vec<String> {
    let mut missing = Vec::new();
    if !console_allowed(status) {
        missing.push(console_rule());
    }
    if !internal_console_allowed(status) {
        missing.push(internal_console_rule());
    }
    if !webhook_allowed(status) {
        missing.push(webhook_rule());
    }
    missing
}

/// Returns true when the `ufw` binary is available.
#[must_use]
pub fn ufw_installed() -> bool {
    Command::new("sh")
        .args(["-c", "command -v ufw"])
        .output()
        .is_ok_and(|result| result.status.success())
}

/// Reads the live `ufw` state, or `None` when it cannot be reported.
pub fn ufw_status() -> Result<Option<FirewallStatus>> {
    if !ufw_installed() {
        return Ok(None);
    }
    let output = Command::new("ufw")
        .args(["status"])
        .output()
        .context("failed to run ufw status")?;
    if !output.status.success() {
        return Ok(None);
    }
    Ok(Some(parse_status(&String::from_utf8_lossy(&output.stdout))))
}
