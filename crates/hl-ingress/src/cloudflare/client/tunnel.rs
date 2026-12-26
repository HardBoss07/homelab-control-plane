use rand::RngCore;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::cloudflare::TunnelSummary;
use crate::error::{IngressError, IngressResult};

use super::{CloudflareClient, CreatedTunnel};

const TUNNEL_SECRET_BYTES: usize = 32;

impl CloudflareClient {
    /// Creates a named tunnel and returns its credentials document.
    pub async fn create_tunnel(&self, name: &str) -> IngressResult<CreatedTunnel> {
        let mut secret = [0_u8; TUNNEL_SECRET_BYTES];
        rand::rng().fill_bytes(&mut secret);
        let tunnel_secret = base64_encode(&secret);
        let url = self.endpoint(&format!("/accounts/{}/cfd_tunnel", self.account_id));
        let value = self
            .execute(self.http.post(url).json(&json!({
                "name": name,
                "tunnel_secret": tunnel_secret,
                "config_src": "cloudflare",
            })))
            .await?;
        let result = value
            .get("result")
            .ok_or_else(|| IngressError::Provider("tunnel create response has no result".into()))?;
        let id = result
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| IngressError::Provider("tunnel create response has no id".into()))?
            .to_owned();
        let credentials_json = Zeroizing::new(serde_json::to_string(&json!({
            "AccountTag": self.account_id,
            "TunnelSecret": tunnel_secret,
            "TunnelID": id,
        }))?);
        Ok(CreatedTunnel {
            id,
            name: name.to_owned(),
            credentials_json,
        })
    }

    /// Lists active tunnels for the configured account.
    pub async fn list_tunnels(&self) -> IngressResult<Vec<TunnelSummary>> {
        let url = self.endpoint(&format!("/accounts/{}/cfd_tunnel", self.account_id));
        let value = self
            .execute(self.http.get(url).query(&[("is_deleted", "false")]))
            .await?;
        let result = value
            .get("result")
            .cloned()
            .ok_or_else(|| IngressError::Provider("tunnel list response has no result".into()))?;
        Ok(serde_json::from_value(result)?)
    }

    /// Fetches the connector token for a remotely-managed tunnel.
    pub async fn get_tunnel_token(&self, tunnel_id: &str) -> IngressResult<Zeroizing<String>> {
        let url = self.endpoint(&format!(
            "/accounts/{}/cfd_tunnel/{tunnel_id}/token",
            self.account_id
        ));
        let value = self.execute(self.http.get(url)).await?;
        let token = value
            .get("result")
            .and_then(|result| {
                result
                    .as_str()
                    .or_else(|| result.get("token").and_then(Value::as_str))
            })
            .map(str::trim)
            .filter(|token| !token.is_empty())
            .ok_or_else(|| {
                IngressError::Provider(
                    "Cloudflare did not return a connector token; the tunnel may be \
                     locally-managed. Provide the tunnel credentials JSON or token instead."
                        .into(),
                )
            })?;
        Ok(Zeroizing::new(token.to_owned()))
    }

    /// Deletes a Cloudflare Tunnel by id after clearing active connections.
    pub async fn delete_tunnel(&self, tunnel_id: &str) -> IngressResult<()> {
        let connections_url = self.endpoint(&format!(
            "/accounts/{}/cfd_tunnel/{tunnel_id}/connections",
            self.account_id
        ));
        if let Err(error) = self.execute(self.http.delete(connections_url)).await {
            let lowered = error.to_string().to_ascii_lowercase();
            if !lowered.contains("not found")
                && !lowered.contains("no such")
                && !lowered.contains("does not exist")
            {
                return Err(error);
            }
        }
        let url = self.endpoint(&format!(
            "/accounts/{}/cfd_tunnel/{tunnel_id}",
            self.account_id
        ));
        self.execute(self.http.delete(url)).await?;
        Ok(())
    }
}

/// Converts a Cloudflare connector token into the credentials JSON document
/// cloudflared reads from `credentials.json`.
pub fn credentials_from_connector_token(token: &str) -> IngressResult<Zeroizing<String>> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return Err(IngressError::Provider("connector token is empty".into()));
    }
    let bytes = Zeroizing::new(decode_base64(trimmed)?);
    let value: Value = serde_json::from_slice(&bytes).map_err(|_| {
        IngressError::Provider("connector token is not valid base64-encoded JSON".into())
    })?;
    let field = |key: &str| -> IngressResult<&str> {
        value
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .ok_or_else(|| {
                IngressError::Provider(format!(
                    "connector token is missing the {key} field; paste the tunnel credentials JSON instead"
                ))
            })
    };
    let account = field("a")?;
    let tunnel_id = field("t")?;
    let secret = field("s")?;
    Ok(Zeroizing::new(serde_json::to_string(&json!({
        "AccountTag": account,
        "TunnelSecret": secret,
        "TunnelID": tunnel_id,
    }))?))
}

fn decode_base64(input: &str) -> IngressResult<Vec<u8>> {
    let cleaned = input
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect::<Vec<_>>();
    if cleaned.is_empty() {
        return Err(IngressError::Provider("connector token is empty".into()));
    }
    let mut padded = cleaned;
    while padded.len() % 4 != 0 {
        padded.push(b'=');
    }
    let mut output = Vec::with_capacity(padded.len() / 4 * 3);
    let (chunks, _remainder) = padded.as_chunks::<4>();
    let mut seen_padding = false;
    for chunk in chunks {
        if seen_padding {
            return Err(IngressError::Provider(
                "connector token has invalid base64 padding".into(),
            ));
        }
        let mut values = [0_u8; 4];
        let mut padding = 0_usize;
        for (index, byte) in chunk.iter().copied().enumerate() {
            if byte == b'=' {
                padding += 1;
                seen_padding = true;
                values[index] = 0;
            } else {
                if seen_padding {
                    return Err(IngressError::Provider(
                        "connector token has invalid base64 padding".into(),
                    ));
                }
                values[index] = base64_value(byte).ok_or_else(|| {
                    IngressError::Provider("connector token is not valid base64".into())
                })?;
            }
        }
        if padding > 2 {
            return Err(IngressError::Provider(
                "connector token has invalid base64 padding".into(),
            ));
        }
        let combined = (u32::from(values[0]) << 18)
            | (u32::from(values[1]) << 12)
            | (u32::from(values[2]) << 6)
            | u32::from(values[3]);
        output.push((combined >> 16) as u8);
        if padding < 2 {
            output.push((combined >> 8) as u8);
        }
        if padding == 0 {
            output.push(combined as u8);
        }
    }
    Ok(output)
}

fn base64_value(byte: u8) -> Option<u8> {
    match byte {
        b'A'..=b'Z' => Some(byte - b'A'),
        b'a'..=b'z' => Some(byte - b'a' + 26),
        b'0'..=b'9' => Some(byte - b'0' + 52),
        b'+' | b'-' => Some(62),
        b'/' | b'_' => Some(63),
        _ => None,
    }
}

fn base64_encode(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let first = chunk[0] as u32;
        let second = chunk.get(1).copied().unwrap_or(0) as u32;
        let third = chunk.get(2).copied().unwrap_or(0) as u32;
        let value = (first << 16) | (second << 8) | third;
        encoded.push(ALPHABET[(value >> 18) as usize & 63] as char);
        encoded.push(ALPHABET[(value >> 12) as usize & 63] as char);
        encoded.push(if chunk.len() > 1 {
            ALPHABET[(value >> 6) as usize & 63] as char
        } else {
            '='
        });
        encoded.push(if chunk.len() > 2 {
            ALPHABET[value as usize & 63] as char
        } else {
            '='
        });
    }
    encoded
}
