//! Bind address parsing with wildcard rejection.

use std::net::SocketAddr;

/// Parses a bind address and rejects any unspecified (wildcard) IP form.
///
/// Parsing the address catches every IPv4 and IPv6 spelling, including
/// `0.0.0.0`, `::`, and the expanded `0:0:0:0:0:0:0:0`.
pub fn parse_guarded_bind(raw: &str, allow_unspecified: bool) -> Result<SocketAddr, String> {
    let address: SocketAddr = raw
        .parse()
        .map_err(|_| format!("invalid socket address '{raw}'"))?;
    if !allow_unspecified && address.ip().is_unspecified() {
        return Err(format!("address '{raw}' binds every interface"));
    }
    Ok(address)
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
