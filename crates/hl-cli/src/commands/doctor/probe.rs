//! Raw TCP and HTTP probe helpers for the doctor checks.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const READ_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_PROBE_BYTES: u64 = 64 * 1024;

/// Sends one HTTP request bytes and returns the raw response.
pub(crate) fn exchange(address: &str, request: &[u8]) -> Result<String, String> {
    let mut stream = connect(address)?;
    stream
        .set_read_timeout(Some(READ_TIMEOUT))
        .map_err(|error| error.to_string())?;
    stream
        .write_all(request)
        .map_err(|error| error.to_string())?;
    let mut response = String::new();
    stream
        .take(MAX_PROBE_BYTES)
        .read_to_string(&mut response)
        .map_err(|error| error.to_string())?;
    Ok(response)
}

/// Returns the HTTP status line of a raw response.
pub(crate) fn first_line(response: &str) -> String {
    response
        .lines()
        .next()
        .unwrap_or("no response")
        .trim()
        .to_owned()
}

/// Parses the numeric status code from a raw HTTP response, if any.
pub(crate) fn status_code(response: &str) -> Option<u16> {
    first_line(response)
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
}

/// Opens one TCP connection to `address`, trying every resolved socket.
pub(crate) fn connect(address: &str) -> Result<TcpStream, String> {
    let addresses = address
        .to_socket_addrs()
        .map_err(|error| format!("invalid address: {error}"))?;
    let mut last = "no resolved address".to_owned();
    for socket in addresses {
        match TcpStream::connect_timeout(&socket, CONNECT_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(error) => last = format!("{socket}: {error}"),
        }
    }
    Err(last)
}
