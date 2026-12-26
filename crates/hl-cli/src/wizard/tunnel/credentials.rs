//! Tunnel credential acquisition for reuse and manual setup modes.

use anyhow::{Context, Result};
use hl_ingress::{CloudflareClient, TunnelSummary, credentials_from_connector_token};
use zeroize::Zeroizing;

use crate::prompts::Prompt;

/// Obtains tunnel credentials either from the Cloudflare connector token API
/// or from a masked paste / credentials JSON file.
pub(super) async fn resolve_reused_credentials(
    prompt: &mut dyn Prompt,
    client: Option<&CloudflareClient>,
    tunnel: Option<&TunnelSummary>,
    expected_tunnel_id: Option<&str>,
) -> Result<Zeroizing<String>> {
    if let (Some(client), Some(tunnel)) = (client, tunnel)
        && tunnel.remote_config != Some(false)
    {
        match client.get_tunnel_token(&tunnel.id).await {
            Ok(token) => match credentials_from_connector_token(token.as_str()) {
                Ok(credentials) => {
                    let expected = expected_tunnel_id.unwrap_or(&tunnel.id);
                    if let Err(error) = validate_tunnel_id_match(&credentials, expected) {
                        prompt.message(&format!(
                            "Cloudflare returned a connector token that did not match the selected tunnel \
                             ({error}); provide the tunnel credentials JSON instead."
                        ))?;
                    } else {
                        prompt.message(
                            "Fetched the connector token for the remotely-managed tunnel from Cloudflare.",
                        )?;
                        return Ok(credentials);
                    }
                }
                Err(error) => {
                    prompt.message(&format!(
                        "Cloudflare returned a connector token that could not be converted \
                         ({error}); provide the tunnel credentials JSON instead."
                    ))?;
                }
            },
            Err(error) => {
                prompt.message(&format!(
                    "Could not fetch a connector token from Cloudflare ({error}). \
                     Provide the tunnel credentials JSON or connector token."
                ))?;
            }
        }
    }
    print_instructions(prompt)?;
    let options = vec![
        "Paste tunnel credentials JSON or connector token (hidden input)".to_owned(),
        "Read tunnel credentials JSON from a file path".to_owned(),
    ];
    loop {
        let choice = prompt.select("Tunnel credentials source", &options)?;
        let result = if choice == 0 {
            let pasted = prompt
                .password("Paste tunnel credentials JSON or connector token (input hidden)")?;
            parse_credentials_input(&pasted)
        } else {
            let path = prompt.text("Tunnel credentials JSON path", None)?;
            read_credentials(&path)
        };
        match result {
            Ok(credentials) => {
                if let Some(expected) = expected_tunnel_id
                    && let Err(error) = validate_tunnel_id_match(&credentials, expected)
                {
                    prompt.message(&format!("{error}. Try again."))?;
                    continue;
                }
                return Ok(credentials);
            }
            Err(error) => prompt.message(&format!("{error}. Try again."))?,
        }
    }
}

/// Ensures the `TunnelID` field inside `credentials_json` matches `expected_id`.
pub fn validate_tunnel_id_match(credentials_json: &str, expected_id: &str) -> Result<()> {
    let value: serde_json::Value =
        serde_json::from_str(credentials_json).context("tunnel credentials must be JSON")?;
    let actual_id = value
        .get("TunnelID")
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .context("tunnel credentials are missing TunnelID")?;
    anyhow::ensure!(
        actual_id == expected_id.trim(),
        "tunnel credentials TunnelID '{actual_id}' does not match expected tunnel '{expected_id}'"
    );
    Ok(())
}

fn print_instructions(prompt: &mut dyn Prompt) -> Result<()> {
    prompt.message("How to obtain Cloudflare Tunnel credentials:")?;
    prompt.message(
        "  Remotely-managed tunnel: Cloudflare Zero Trust dashboard -> Networks -> \
         Tunnels -> select the tunnel -> Configure -> install connector. Copy the \
         connector token after --token in the install command, or paste the JSON.",
    )?;
    prompt.message(
        "  Locally-managed tunnel: use the credentials JSON created by `cloudflared \
         tunnel create` (usually /etc/cloudflared/<TUNNEL_ID>.json or \
         ~/.cloudflared/<TUNNEL_ID>.json), or copy its JSON contents.",
    )?;
    Ok(())
}

/// Accepts either a credentials JSON object or a base64 connector token.
pub fn parse_credentials_input(input: &str) -> Result<Zeroizing<String>> {
    let trimmed = input.trim();
    anyhow::ensure!(!trimmed.is_empty(), "tunnel credentials are empty");
    if trimmed.starts_with('{') {
        return validate_credentials_json(trimmed);
    }
    let converted = credentials_from_connector_token(trimmed)
        .context("pasted value is neither tunnel credentials JSON nor a valid connector token")?;
    Ok(converted)
}

/// Reads and validates a tunnel credentials JSON file.
pub fn read_credentials(path: &str) -> Result<Zeroizing<String>> {
    let trimmed = path.trim();
    anyhow::ensure!(!trimmed.is_empty(), "tunnel credentials file path is empty");
    let text =
        std::fs::read_to_string(trimmed).with_context(|| format!("failed to read {trimmed}"))?;
    validate_credentials_json(&text)
}

fn validate_credentials_json(text: &str) -> Result<Zeroizing<String>> {
    let value: serde_json::Value =
        serde_json::from_str(text).context("tunnel credentials must be JSON")?;
    for key in ["AccountTag", "TunnelSecret", "TunnelID"] {
        let present = value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .is_some_and(|value| !value.trim().is_empty());
        anyhow::ensure!(present, "tunnel credentials are missing {key}");
    }
    Ok(Zeroizing::new(text.trim().to_owned()))
}
