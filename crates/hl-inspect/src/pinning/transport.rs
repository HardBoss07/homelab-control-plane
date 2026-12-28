//! Synchronous HTTP transport abstraction for registry queries.

use std::collections::BTreeMap;
use std::process::Command;

use thiserror::Error;

/// One HTTP GET request sent to an official registry API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

/// One HTTP response returned by a registry transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    pub body: String,
}

/// Transport failures that map to explicit offline or request errors.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum TransportError {
    #[error("registry is offline or unreachable: {0}")]
    Offline(String),
    #[error("registry request failed: {0}")]
    Failed(String),
}

/// Injectable transport so offline tests can supply deterministic responses.
pub trait RegistryTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError>;
}

/// Production transport backed by the `curl` CLI hook.
#[derive(Debug, Clone, Copy, Default)]
pub struct CurlTransport;

const CURL_TIMEOUT_SECS: &str = "20";
const CURL_MAX_FILESIZE_BYTES: &str = "10485760";
const DEFAULT_ACCEPT: &str = "application/json, application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json, application/vnd.docker.distribution.manifest.v2+json";

impl RegistryTransport for CurlTransport {
    fn send(&self, request: &HttpRequest) -> Result<HttpResponse, TransportError> {
        let mut command = Command::new("curl");
        command.args([
            "-sS",
            "-L",
            "-i",
            "--proto",
            "=https",
            "--max-time",
            CURL_TIMEOUT_SECS,
            "--max-filesize",
            CURL_MAX_FILESIZE_BYTES,
        ]);
        let mut accept_sent = false;
        for (name, value) in &request.headers {
            if name.eq_ignore_ascii_case("accept") {
                if accept_sent {
                    continue;
                }
                accept_sent = true;
            }
            command.arg("-H").arg(format!("{name}: {value}"));
        }
        if !accept_sent {
            command.arg("-H").arg(format!("Accept: {DEFAULT_ACCEPT}"));
        }
        command.arg("--").arg(&request.url);
        let output = command
            .output()
            .map_err(|error| TransportError::Offline(format!("failed to launch curl: {error}")))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(if output.status.code() == Some(63) {
                TransportError::Failed("response exceeds maximum allowed size".into())
            } else {
                TransportError::Offline(if stderr.is_empty() {
                    format!("curl exited with status {:?}", output.status.code())
                } else {
                    stderr
                })
            });
        }
        let text = String::from_utf8_lossy(&output.stdout);
        parse_curl_response(&text)
    }
}

pub fn parse_curl_response(text: &str) -> Result<HttpResponse, TransportError> {
    let normalized = text.replace("\r\n", "\n");
    let mut remaining = normalized.as_str();
    let mut final_status = None;
    let mut final_headers = BTreeMap::new();
    let mut body = "";
    while starts_http_status_line(remaining) {
        let (header_part, after) = remaining.split_once("\n\n").unwrap_or((remaining, ""));
        let (status, headers) = parse_header_block(header_part)?;
        final_status = Some(status);
        final_headers = headers;
        if starts_http_status_line(after) {
            remaining = after;
            continue;
        }
        body = after;
        break;
    }
    let status = final_status
        .ok_or_else(|| TransportError::Failed("response is missing HTTP status".into()))?;
    Ok(HttpResponse {
        status,
        headers: final_headers,
        body: body.to_owned(),
    })
}

fn starts_http_status_line(text: &str) -> bool {
    let first = text.lines().next().unwrap_or("");
    let mut parts = first.split_whitespace();
    let version = parts.next().unwrap_or("");
    let code = parts.next().unwrap_or("");
    version.starts_with("HTTP/") && code.parse::<u16>().is_ok()
}

fn parse_header_block(
    header_part: &str,
) -> Result<(u16, BTreeMap<String, String>), TransportError> {
    let mut lines = header_part.lines();
    let status_line = lines
        .next()
        .ok_or_else(|| TransportError::Failed("response is missing status line".into()))?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|value| value.parse::<u16>().ok())
        .ok_or_else(|| TransportError::Failed(format!("invalid status line: {status_line}")))?;
    let mut headers = BTreeMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    Ok((status, headers))
}
