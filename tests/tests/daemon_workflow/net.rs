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
fn accepts_loopback_and_tailscale_addresses() {
    for raw in ["127.0.0.1:8787", "[::1]:8787", "100.64.0.1:8443"] {
        let address = parse_guarded_bind(raw, false).expect("address should parse");
        assert!(!address.ip().is_unspecified());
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
fn explicit_override_allows_wildcard_binding() {
    assert!(parse_guarded_bind("0.0.0.0:8787", true).is_ok());
    assert!(parse_guarded_bind("[::]:8787", true).is_ok());
    assert!(parse_guarded_bind("not-an-address", true).is_err());
}
