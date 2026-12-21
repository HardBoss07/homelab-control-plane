//! Pure `ufw` status parsing and the exact rule commands the node needs.

use std::process::Command;

use anyhow::{Context, Result};
use hl_core::WEB_CONSOLE_PORT;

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

fn is_allow(rule: &str) -> bool {
    rule.split_whitespace()
        .any(|token| token.eq_ignore_ascii_case("ALLOW"))
}

fn mentions_port(rule: &str, port: u16) -> bool {
    rule.split_whitespace().any(|token| {
        token
            .split('/')
            .next()
            .and_then(|base| base.parse::<u16>().ok())
            == Some(port)
    })
}

/// Returns true when the operator console port is already allowed.
#[must_use]
pub fn console_allowed(status: &FirewallStatus) -> bool {
    status
        .rules
        .iter()
        .any(|rule| is_allow(rule) && mentions_port(rule, WEB_CONSOLE_PORT))
}

/// Returns true when the Docker bridge webhook listener is already allowed.
#[must_use]
pub fn webhook_allowed(status: &FirewallStatus) -> bool {
    status.rules.iter().any(|rule| {
        is_allow(rule)
            && mentions_port(rule, WEBHOOK_PORT)
            && (rule.contains(BRIDGE_GATEWAY) || rule.contains(BRIDGE_POOL))
    })
}

/// Returns true when the Docker bridge already reaches the internal console
/// listener Traefik proxies `control.<domain>` to.
#[must_use]
pub fn internal_console_allowed(status: &FirewallStatus) -> bool {
    status.rules.iter().any(|rule| {
        is_allow(rule)
            && mentions_port(rule, WEB_CONSOLE_PORT)
            && (rule.contains(BRIDGE_GATEWAY) || rule.contains(BRIDGE_POOL))
    })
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
