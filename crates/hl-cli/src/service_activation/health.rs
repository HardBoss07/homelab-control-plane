//! Readiness probe for the daemon console `/healthz` endpoint.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

const WEB_CONSOLE_PORT: u16 = 8443;

/// Returns true when a `/healthz` response carries a 200 status line.
#[must_use]
pub fn response_ok(response: &str) -> bool {
    response
        .lines()
        .next()
        .is_some_and(|line| line.starts_with("HTTP/1.1 200") || line.starts_with("HTTP/1.0 200"))
}

/// Sends one `/healthz` request to the daemon console address.
pub(super) fn ready(tailscale_ip: &str) -> bool {
    let host = if tailscale_ip.trim().is_empty() {
        "127.0.0.1"
    } else {
        tailscale_ip.trim()
    };
    let address = format!("{host}:{WEB_CONSOLE_PORT}");
    let Ok(mut stream) = TcpStream::connect(&address) else {
        return false;
    };
    if stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .is_err()
    {
        return false;
    }
    let request = format!("GET /healthz HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).is_err() {
        return false;
    }
    let mut response = String::new();
    stream.read_to_string(&mut response).is_ok() && response_ok(&response)
}
