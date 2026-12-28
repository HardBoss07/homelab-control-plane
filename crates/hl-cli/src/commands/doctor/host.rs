//! Kernel buffer and hostname DNS diagnostics for `hl-cli doctor`.
//!
//! Both checks are read-only. The QUIC buffer check is advisory: it never
//! fails the doctor run because raising `net.core.rmem_max` and
//! `net.core.wmem_max` requires root and the control plane never mutates
//! kernel settings on its own.

use std::net::ToSocketAddrs;

use hl_core::PathLayout;

use crate::rmem::{QUIC_BUFFER_KEYS, QUIC_BUFFER_TARGET_BYTES, read_buffer_ceiling};

use super::checks::{Check, CheckStatus};

/// Checks that the kernel UDP receive and send buffer ceilings are large
/// enough for QUIC.
///
/// cloudflared's QUIC transport degrades when `net.core.rmem_max` or
/// `net.core.wmem_max` is too small, which shows up as flapping tunnels and
/// Cloudflare Error 1033. The check is advisory only: a low value produces a
/// warning with the exact fix and doctor still exits zero.
#[must_use]
pub fn check_quic_buffers() -> Check {
    let readings = QUIC_BUFFER_KEYS.map(|(_, path)| read_buffer_ceiling(path));
    quic_buffer_verdict(readings)
}

/// Pure verdict helper so tests can exercise every branch without procfs.
///
/// The tuple order matches `QUIC_BUFFER_KEYS`:
/// `(net.core.rmem_max, net.core.wmem_max)`. `None` means unreadable or
/// unparseable.
#[must_use]
pub fn quic_buffer_verdict(current: [Option<u64>; 2]) -> Check {
    let mut issues: Vec<String> = Vec::new();
    for ((key, _), value) in QUIC_BUFFER_KEYS.into_iter().zip(current) {
        match value {
            Some(value) if value >= QUIC_BUFFER_TARGET_BYTES => {}
            Some(value) => issues.push(format!(
                "{key} is {value} bytes, QUIC needs at least {QUIC_BUFFER_TARGET_BYTES}. \
                 Apply it now with `sudo sysctl -w {key}={QUIC_BUFFER_TARGET_BYTES}` and \
                 persist it with a drop-in file under /etc/sysctl.d/"
            )),
            None => issues.push(format!(
                "{key} is unreadable or unparseable; verify it is at least \
                 {QUIC_BUFFER_TARGET_BYTES} with `sysctl {key}`"
            )),
        }
    }
    if issues.is_empty() {
        return Check::pass(
            "QUIC buffer ceilings",
            format!(
                "net.core.rmem_max and net.core.wmem_max are at least {QUIC_BUFFER_TARGET_BYTES} bytes"
            ),
        );
    }
    let issue = issues.join("; ");
    Check::warn("QUIC buffer ceilings", issue)
}

/// UIDs commonly used inside container images that the control plane runs.
pub const CONTAINER_COLLISION_UIDS: [u32; 4] = [33, 999, 1000, 1001];

/// GIDs commonly used inside container images that the control plane runs.
pub const CONTAINER_COLLISION_GIDS: [u32; 4] = [33, 999, 1000, 1001];

/// Parses the numeric uid emitted by `id -u` without touching host accounts.
#[must_use]
pub fn parse_uid_output(output: &str) -> Option<u32> {
    output.trim().parse().ok()
}

/// Pure verdict for the `homelab` service account UID collision check.
#[must_use]
pub fn service_account_uid_verdict(uid: Option<u32>) -> Check {
    let Some(uid) = uid else {
        return Check::warn(
            "service account uid",
            "could not resolve the homelab service account uid; verify it exists with `getent passwd homelab`",
        );
    };
    if CONTAINER_COLLISION_UIDS.contains(&uid) {
        return Check::warn(
            "service account uid",
            format!(
                "homelab uid {uid} collides with a common container uid (33 www-data, \
                 999 mysql/redis, 1000/1001 regular users). Container processes could read or \
                 write host files owned by homelab. Do not use Docker userns-remap; plan \
                 a manual UID migration and ownership repair instead."
            ),
        );
    }
    Check::pass(
        "service account uid",
        format!("homelab uid {uid} does not collide with common container uids"),
    )
}

/// Resolves the host `homelab` uid and reports collisions without crashing.
#[must_use]
pub fn check_service_account_uid() -> Check {
    let uid = std::process::Command::new("id")
        .arg("-u")
        .arg(hl_core::HOMELAB_USER)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .and_then(|text| parse_uid_output(&text));
    service_account_uid_verdict(uid)
}

/// Pure verdict for the `homelab` service account GID collision check.
#[must_use]
pub fn service_account_gid_verdict(gid: Option<u32>) -> Check {
    let Some(gid) = gid else {
        return Check::warn(
            "service account gid",
            "could not resolve the homelab service account gid; verify it exists with `getent group homelab`",
        );
    };
    if CONTAINER_COLLISION_GIDS.contains(&gid) {
        return Check::warn(
            "service account gid",
            format!(
                "homelab gid {gid} collides with a common container gid (33 www-data, \
                 999 mysql/redis, 1000/1001 regular users). Container processes could read or \
                 write host files owned by homelab. Do not use Docker userns-remap; plan \
                 a manual GID migration and ownership repair instead."
            ),
        );
    }
    Check::pass(
        "service account gid",
        format!("homelab gid {gid} does not collide with common container gids"),
    )
}

/// Resolves the host `homelab` gid and reports collisions without crashing.
#[must_use]
pub fn check_service_account_gid() -> Check {
    let gid = std::process::Command::new("id")
        .arg("-g")
        .arg(hl_core::HOMELAB_USER)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .and_then(|text| parse_uid_output(&text));
    service_account_gid_verdict(gid)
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
