//! Bind address parsing with private network guards.

use std::net::{IpAddr, SocketAddr};

/// Parses a bind address and accepts only loopback, Tailscale CGNAT, and
/// Docker bridge IPs unless `allow_non_private` is set.
///
/// Parsing the address catches every IPv4 and IPv6 spelling, including
/// `0.0.0.0`, `::`, and the expanded `0:0:0:0:0:0:0:0`.
pub fn parse_guarded_bind(raw: &str, allow_non_private: bool) -> Result<SocketAddr, String> {
    let address: SocketAddr = raw
        .parse()
        .map_err(|_| format!("invalid socket address '{raw}'"))?;
    if !allow_non_private && !is_permitted_bind(address.ip()) {
        return Err(format!(
            "address '{raw}' is not loopback, Tailscale CGNAT, or a Docker bridge address"
        ));
    }
    Ok(address)
}

/// Returns true for loopback, `100.64.0.0/10`, and `172.16.0.0/12`.
fn is_permitted_bind(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [first, second, ..] = v4.octets();
            ip.is_loopback()
                || (first == 100 && (64..=127).contains(&second))
                || (first == 172 && (16..=31).contains(&second))
        }
        IpAddr::V6(_) => ip.is_loopback(),
    }
}

/// Parses a bind address and requires a loopback IP for unauthenticated IPC.
pub fn parse_loopback_bind(raw: &str) -> Result<SocketAddr, String> {
    let address: SocketAddr = raw
        .parse()
        .map_err(|_| format!("invalid socket address '{raw}'"))?;
    if !address.ip().is_loopback() {
        return Err(format!("address '{raw}' is not loopback"));
    }
    Ok(address)
}
