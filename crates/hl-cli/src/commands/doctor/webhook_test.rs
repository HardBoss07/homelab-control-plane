//! Signed GitHub `ping` self-test for the configured webhook endpoint.

use hmac::{Hmac, Mac};
use sha2::Sha256;

use super::checks;

/// Vault admin key holding the GitHub webhook secret.
pub const SECRET_KEY: &str = hl_core::GITHUB_WEBHOOK_SECRET_KEY;

const PROVIDER_PATH: &str = "/webhooks/github";
const PAYLOAD: &[u8] = br#"{"zen":"homelab doctor self-test"}"#;

/// Signs and sends one `ping` delivery, accepting only a `2xx` response.
pub fn send(address: &str, secret: &[u8]) -> Result<String, String> {
    if secret.is_empty() {
        return Err(format!("vault key {SECRET_KEY} is empty"));
    }
    let delivery = format!("doctor-{}-{}", crate::util::now_unix(), std::process::id());
    let request = signed_request(address, secret, &delivery, PAYLOAD)?;
    let response = checks::exchange(address, &request)?;
    let status = checks::first_line(&response);
    let accepted = status.starts_with("HTTP/1.1 2") || status.starts_with("HTTP/1.0 2");
    if accepted {
        Ok(format!("{address} accepted the signed ping ({status})"))
    } else {
        Err(format!("{address} rejected the signed ping: {status}"))
    }
}

/// Builds the complete HTTP request, including the HMAC signature header.
pub fn signed_request(
    address: &str,
    secret: &[u8],
    delivery: &str,
    body: &[u8],
) -> Result<Vec<u8>, String> {
    let signature = signature(secret, body)?;
    let head = format!(
        "POST {PROVIDER_PATH} HTTP/1.1\r\n\
         Host: {address}\r\n\
         Content-Type: application/json\r\n\
         Content-Length: {}\r\n\
         X-GitHub-Event: ping\r\n\
         X-GitHub-Delivery: {delivery}\r\n\
         X-Hub-Signature-256: {signature}\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    let mut request = head.into_bytes();
    request.extend_from_slice(body);
    Ok(request)
}

/// Returns the `sha256=` prefixed HMAC used by the GitHub provider.
pub fn signature(secret: &[u8], body: &[u8]) -> Result<String, String> {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret).map_err(|_| "invalid webhook secret".to_owned())?;
    mac.update(body);
    Ok(format!(
        "sha256={}",
        hex::encode(mac.finalize().into_bytes())
    ))
}
