//! Bind address guards reject every unspecified IP spelling.

use homelab_d::net::{parse_guarded_bind, parse_loopback_bind};

#[test]
fn rejects_ipv4_and_ipv6_wildcard_spellings() {
    for raw in [
        "0.0.0.0:8787",
        "[::]:8787",
        "[0:0:0:0:0:0:0:0]:8787",
        "::",
        "[::]",
    ] {
        assert!(
            parse_guarded_bind(raw, false).is_err(),
            "wildcard address {raw} must be rejected"
        );
    }
}

#[test]
fn accepts_loopback_tailscale_and_docker_bridge_addresses() {
    for raw in [
        "127.0.0.1:8787",
        "127.9.9.9:8787",
        "[::1]:8787",
        "100.64.0.1:8443",
        "100.127.255.254:8787",
        "172.17.0.1:8787",
        "172.31.255.1:8787",
    ] {
        let address = parse_guarded_bind(raw, false).expect("address should parse");
        assert!(!address.ip().is_unspecified());
    }
}

#[test]
fn rejects_lan_and_public_addresses() {
    for raw in [
        "192.168.1.10:8443",
        "10.0.0.5:8443",
        "8.8.8.8:8443",
        "172.15.0.1:8443",
        "172.32.0.1:8443",
        "[fd00::1]:8443",
    ] {
        assert!(
            parse_guarded_bind(raw, false).is_err(),
            "non-private address {raw} must be rejected"
        );
    }
}

#[test]
fn ipc_binding_requires_loopback() {
    for raw in ["127.0.0.1:8788", "[::1]:8788"] {
        assert!(parse_loopback_bind(raw).is_ok(), "{raw} should be loopback");
    }
    for raw in [
        "0.0.0.0:8788",
        "[::]:8788",
        "100.64.0.1:8788",
        "192.168.1.10:8788",
        "not-an-address",
    ] {
        assert!(
            parse_loopback_bind(raw).is_err(),
            "{raw} must not be accepted for unauthenticated IPC"
        );
    }
}

#[test]
fn explicit_override_allows_non_private_binding() {
    for raw in [
        "0.0.0.0:8787",
        "[::]:8787",
        "192.168.1.10:8443",
        "8.8.8.8:8443",
    ] {
        assert!(
            parse_guarded_bind(raw, true).is_ok(),
            "override must allow {raw}"
        );
    }
    assert!(parse_guarded_bind("not-an-address", true).is_err());
}
