//! Pure firewall rules and the shared Restic preparation commands.
//!
//! These tests exercise decision logic only; they never mutate the live
//! `ufw` firewall or the host filesystem.

use hl_cli::firewall::{
    BRIDGE_GATEWAY, BRIDGE_POOL, MANAGED_ROOT, MESH_INTERFACE, WEBHOOK_PORT, console_allowed,
    console_rule, dropin_content, internal_console_allowed, internal_console_rule, local_path,
    missing_rules, needs_dropin, parse_status, rule_summary, webhook_allowed, webhook_rule,
};
use hl_core::{HOMELAB_USER, RESTIC_DROPIN, restic_prepare_commands};

const ACTIVE_STATUS: &str = "\
Status: active

To                         Action      From
--                         ------      ----
8443/tcp                   ALLOW       Anywhere
172.17.0.1 8787            ALLOW       172.16.0.0/12
172.17.0.1 8443            ALLOW       172.16.0.0/12
";

const EMPTY_STATUS: &str = "\
Status: active

To                         Action      From
--                         ------      ----
";

#[test]
fn rule_commands_match_documented_manual_workarounds() {
    assert_eq!(
        console_rule(),
        "ufw allow in on tailscale0 to any port 8443 proto tcp"
    );
    assert_eq!(
        webhook_rule(),
        format!("ufw allow from {BRIDGE_POOL} to {BRIDGE_GATEWAY} port {WEBHOOK_PORT} proto tcp")
    );
    assert_eq!(
        internal_console_rule(),
        format!("ufw allow from {BRIDGE_POOL} to {BRIDGE_GATEWAY} port 8443 proto tcp")
    );
    assert!(console_rule().contains(MESH_INTERFACE));
    assert!(console_rule().contains("8443"));
    assert!(webhook_rule().contains(BRIDGE_GATEWAY));
    assert!(webhook_rule().contains(BRIDGE_POOL));
    assert!(internal_console_rule().contains(BRIDGE_GATEWAY));
    assert!(internal_console_rule().contains(BRIDGE_POOL));
    assert!(internal_console_rule().contains("8443"));
}

#[test]
fn rule_summaries_name_port_source_protocol_and_purpose() {
    let console = rule_summary(&console_rule());
    assert!(console.contains("8443/tcp"), "{console}");
    assert!(console.contains(MESH_INTERFACE), "{console}");
    assert!(console.contains("purpose:"), "{console}");
    let webhook = rule_summary(&webhook_rule());
    assert!(webhook.contains("8787/tcp"), "{webhook}");
    assert!(webhook.contains(BRIDGE_POOL), "{webhook}");
    assert!(webhook.contains("purpose:"), "{webhook}");
    let internal = rule_summary(&internal_console_rule());
    assert!(internal.contains("8443/tcp"), "{internal}");
    assert!(internal.contains(BRIDGE_POOL), "{internal}");
    assert!(internal.contains("purpose:"), "{internal}");
}

#[test]
fn parse_status_reads_active_state_and_rule_lines() {
    let status = parse_status(ACTIVE_STATUS);
    assert!(status.active);
    assert_eq!(status.rules.len(), 3);
    let inactive =
        parse_status("Status: inactive\n\nTo                         Action      From\n");
    assert!(!inactive.active);
    assert!(inactive.rules.is_empty());
}

#[test]
fn covered_rules_report_no_missing_rules() {
    let status = parse_status(ACTIVE_STATUS);
    assert!(console_allowed(&status));
    assert!(webhook_allowed(&status));
    assert!(internal_console_allowed(&status));
    assert!(missing_rules(&status).is_empty());
}

#[test]
fn uncovered_rules_are_reported_with_exact_commands() {
    let status = parse_status(EMPTY_STATUS);
    assert!(!console_allowed(&status));
    assert!(!webhook_allowed(&status));
    assert!(!internal_console_allowed(&status));
    assert_eq!(
        missing_rules(&status),
        vec![console_rule(), internal_console_rule(), webhook_rule()]
    );
}

#[test]
fn unrelated_allow_rules_do_not_satisfy_the_prerequisites() {
    let status =
        parse_status("Status: active\n\n8080/tcp                   ALLOW       Anywhere\n");
    assert!(status.active);
    assert!(!console_allowed(&status));
    assert!(!webhook_allowed(&status));
    assert!(!internal_console_allowed(&status));
    assert_eq!(missing_rules(&status).len(), 3);
}

#[test]
fn mesh_console_rule_does_not_satisfy_the_bridge_scope() {
    // The Tailscale mesh rule alone must not count as bridge coverage: Traefik
    // reaches the internal console listener through the Docker bridge gateway.
    let status =
        parse_status("Status: active\n\n8443/tcp                   ALLOW       Anywhere\n");
    assert!(console_allowed(&status));
    assert!(!internal_console_allowed(&status));
    assert_eq!(
        missing_rules(&status),
        vec![internal_console_rule(), webhook_rule()]
    );
}

#[test]
fn bridge_only_console_rule_does_not_satisfy_the_mesh_rule() {
    let status =
        parse_status("Status: active\n\n172.17.0.1 8443            ALLOW       172.16.0.0/12\n");
    assert!(!console_allowed(&status));
    assert_eq!(missing_rules(&status), vec![console_rule(), webhook_rule()]);
}

#[test]
fn non_inbound_allow_rules_are_ignored() {
    let status = parse_status(
        "Status: active\n\n\
         8443/tcp                   ALLOW OUT   Anywhere\n\
         172.17.0.1 8787            ALLOW OUT   172.16.0.0/12\n\
         172.17.0.1 8443            ALLOW OUT   172.16.0.0/12\n\
         172.17.0.1 8443            ALLOW FWD   172.16.0.0/12\n",
    );
    assert!(!console_allowed(&status));
    assert!(!webhook_allowed(&status));
    assert!(!internal_console_allowed(&status));
    assert_eq!(missing_rules(&status).len(), 3);
}

#[test]
fn udp_rules_do_not_satisfy_tcp_ports() {
    let status = parse_status(
        "Status: active\n\n\
         8443/udp                   ALLOW       Anywhere\n\
         172.17.0.1 8787/udp        ALLOW       172.16.0.0/12\n\
         172.17.0.1 8443/udp        ALLOW       172.16.0.0/12\n",
    );
    assert!(!console_allowed(&status));
    assert!(!webhook_allowed(&status));
    assert!(!internal_console_allowed(&status));
}

#[test]
fn bridge_addresses_match_whole_tokens_only() {
    let status = parse_status(
        "Status: active\n\n\
         10.0.0.1 8787              ALLOW       172.17.0.10\n\
         10.0.0.1 8443              ALLOW       172.16.0.0/120\n",
    );
    assert!(!webhook_allowed(&status));
    assert!(!internal_console_allowed(&status));
}

#[test]
fn inbound_allow_and_tailscale_rules_satisfy_prerequisites() {
    let status = parse_status(
        "Status: active\n\n\
         8443/tcp on tailscale0     ALLOW IN    Anywhere\n\
         172.17.0.1 8787/tcp        ALLOW IN    172.16.0.0/12\n\
         172.17.0.1 8443/tcp        ALLOW IN    172.16.0.0/12\n",
    );
    assert!(console_allowed(&status));
    assert!(webhook_allowed(&status));
    assert!(internal_console_allowed(&status));
    assert!(missing_rules(&status).is_empty());
}

#[test]
fn local_path_extracts_only_absolute_local_targets() {
    assert_eq!(
        local_path("/mnt/backups/restic"),
        Some("/mnt/backups/restic".to_owned())
    );
    assert_eq!(
        local_path("local:/mnt/backups/restic"),
        Some("/mnt/backups/restic".to_owned())
    );
    assert_eq!(local_path("s3:bucket/path"), None);
    assert_eq!(local_path("yes"), None);
    assert_eq!(local_path("local:relative/path"), None);
}

#[test]
fn dropin_is_required_only_outside_the_managed_root() {
    assert!(needs_dropin("local:/mnt/backups/restic"));
    assert!(needs_dropin("/mnt/backups/restic"));
    assert!(!needs_dropin("local:/srv/homelab/backups/restic"));
    assert!(!needs_dropin(&format!(
        "local:{MANAGED_ROOT}/backups/restic"
    )));
    assert!(!needs_dropin("s3:bucket/path"));
    assert_eq!(
        dropin_content("/mnt/backups/restic"),
        "[Service]\nReadWritePaths=/mnt/backups/restic\n"
    );
    assert!(RESTIC_DROPIN.ends_with("restic-path.conf"));
}

#[test]
fn restic_prepare_commands_create_a_private_owned_directory() {
    let owner = format!("{HOMELAB_USER}:{HOMELAB_USER}");
    // Safe ASCII paths pass through unquoted by the shared allowlist quoter.
    assert_eq!(
        restic_prepare_commands("/mnt/backups/restic"),
        vec![
            "install -d -m 0700 /mnt/backups/restic".to_owned(),
            format!("chown {owner} /mnt/backups/restic"),
        ]
    );
    // Paths carrying shell metacharacters or quotes are single-quote escaped.
    assert_eq!(
        restic_prepare_commands("/mnt/backups/$(touch pwn); it's"),
        vec![
            "install -d -m 0700 '/mnt/backups/$(touch pwn); it'\\''s'".to_owned(),
            format!("chown {owner} '/mnt/backups/$(touch pwn); it'\\''s'"),
        ]
    );
}
