//! Kernel buffer and hostname DNS diagnostics for `hl-cli doctor`.
//!
//! Both checks are read-only. The QUIC buffer check is advisory: it never
//! fails the doctor run because raising `net.core.rmem_max` requires root
//! and the control plane never mutates kernel settings on its own.

use std::fs;
use std::net::ToSocketAddrs;

use hl_core::{PathLayout, QUIC_UDP_RMEM_MAX_KIB};

use super::checks::{Check, CheckStatus};

/// Kernel knob that caps the UDP receive buffer, read from procfs.
pub const RMEM_MAX_PATH: &str = "/proc/sys/net/core/rmem_max";

/// Byte ceiling QUIC needs for the cloudflared receive buffer.
pub const QUIC_RMEM_MAX_BYTES: u64 = QUIC_UDP_RMEM_MAX_KIB * 1024;

/// Checks that the kernel UDP receive buffer ceiling is large enough for QUIC.
///
/// cloudflared's QUIC transport degrades when `net.core.rmem_max` is too
/// small, which shows up as flapping tunnels and Cloudflare Error 1033. The
/// check is advisory only: a low value produces a warning with the exact fix
/// and doctor still exits zero.
#[must_use]
pub fn check_quic_rmem() -> Check {
    match fs::read_to_string(RMEM_MAX_PATH) {
        Ok(text) => match text.trim().parse::<u64>() {
            Ok(value) => quic_rmem_verdict(Some(value)),
            Err(_) => quic_rmem_verdict(None),
        },
        Err(source) => Check::warn(
            "QUIC receive buffer",
            format!(
                "could not read {RMEM_MAX_PATH} ({source}); verify it is at least \
                 {QUIC_RMEM_MAX_BYTES} with `sysctl net.core.rmem_max`"
            ),
        ),
    }
}

/// Pure verdict helper so tests can exercise every branch without procfs.
#[must_use]
pub fn quic_rmem_verdict(current: Option<u64>) -> Check {
    match current {
        Some(value) if value >= QUIC_RMEM_MAX_BYTES => Check::pass(
            "QUIC receive buffer",
            format!("net.core.rmem_max is {value} bytes, at least {QUIC_RMEM_MAX_BYTES}"),
        ),
        Some(value) => Check::warn(
            "QUIC receive buffer",
            format!(
                "net.core.rmem_max is {value} bytes, QUIC needs at least {QUIC_RMEM_MAX_BYTES}. \
                 Apply it now with `sudo sysctl -w net.core.rmem_max={QUIC_RMEM_MAX_BYTES}` and \
                 persist it with a drop-in file under /etc/sysctl.d/"
            ),
        ),
        None => Check::warn(
            "QUIC receive buffer",
            format!(
                "net.core.rmem_max is unreadable or unparseable; verify it is at least \
                 {QUIC_RMEM_MAX_BYTES} with `sysctl net.core.rmem_max`"
            ),
        ),
    }
}

/// Checks that every planned public hostname resolves.
///
/// A missing Cloudflare tunnel CNAME is the direct cause of Error 1033, so
/// doctor proves the DNS half of the ingress contract here. Record names are
/// tunnel-id independent, so the plan runs with a placeholder id.
#[must_use]
pub fn check_dns_resolution(layout: &PathLayout) -> Check {
    let manifest = match crate::util::read_manifest(layout) {
        Ok(manifest) => manifest,
        Err(error) => {
            return Check {
                name: "hostname DNS",
                status: CheckStatus::Skip,
                detail: format!("no manifest to plan from: {error}"),
            };
        }
    };
    let desired = hl_ingress::plan_ingress(&manifest, "");
    let names: Vec<&str> = desired
        .dns
        .iter()
        .map(|record| record.name.as_str())
        .collect();
    if names.is_empty() {
        return Check::pass(
            "hostname DNS",
            "no public or zero-trust hostnames to resolve",
        );
    }
    let mut checked = 0usize;
    for name in names {
        checked += 1;
        if let Err(error) = format!("{name}:443").to_socket_addrs() {
            return Check::fail(
                "hostname DNS",
                format!(
                    "{name} does not resolve ({error}). The Cloudflare tunnel CNAME is missing \
                     or stale; rerun `hl-cli apply` to recreate it"
                ),
            );
        }
    }
    Check::pass(
        "hostname DNS",
        format!("all {checked} planned hostname(s) resolved"),
    )
}
