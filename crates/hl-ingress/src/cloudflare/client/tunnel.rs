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
