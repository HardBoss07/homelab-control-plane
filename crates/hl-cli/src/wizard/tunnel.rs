use std::collections::BTreeMap;

use anyhow::{Context, Result};
use hl_core::{
    DEFAULT_CF_ACCOUNT_ID_KEY, DEFAULT_CF_API_TOKEN_KEY, DEFAULT_CF_TUNNEL_ID_KEY,
    DEFAULT_CF_ZONE_ID_KEY,
};
use hl_ingress::CloudflareClient;
use hl_wizard::{NodeInitData, WizardEvent};
use zeroize::Zeroizing;

use crate::prompts::Prompt;

/// Descriptive prompt label that keeps the backing vault key visible.
#[must_use]
pub fn cloudflare_prompt_label(key: &str) -> String {
    let description = match key {
        DEFAULT_CF_API_TOKEN_KEY => "Cloudflare API token",
        DEFAULT_CF_ACCOUNT_ID_KEY => "Cloudflare account ID",
        DEFAULT_CF_ZONE_ID_KEY => "Cloudflare zone ID",
        DEFAULT_CF_TUNNEL_ID_KEY => "Cloudflare Tunnel ID",
        _ => return key.to_owned(),
    };
    format!("{description} ({key})")
}

pub async fn collect_cloudflare(prompt: &mut dyn Prompt) -> Result<BTreeMap<String, String>> {
    prompt.message(
        "Create an API token at https://dash.cloudflare.com/profile/api-tokens with Zone:DNS:Edit, Account:Cloudflare Tunnel:Edit, and Account:Access:Apps and Policies:Edit.",
    )?;
    prompt.message(
        "Find the Account ID and Zone ID at https://dash.cloudflare.com/ by selecting your domain, then Overview, then the API sidebar.",
    )?;
    loop {
        let token = prompt.password(&cloudflare_prompt_label(DEFAULT_CF_API_TOKEN_KEY))?;
        let account = prompt.text(&cloudflare_prompt_label(DEFAULT_CF_ACCOUNT_ID_KEY), None)?;
        let zone = prompt.text(&cloudflare_prompt_label(DEFAULT_CF_ZONE_ID_KEY), None)?;
        let client = CloudflareClient::new(token.as_str(), &account, &zone)?;
        match client.verify_zone().await {
            Ok(()) => {
                return Ok(BTreeMap::from([
                    (
                        DEFAULT_CF_API_TOKEN_KEY.to_owned(),
                        token.as_str().to_owned(),
                    ),
                    (DEFAULT_CF_ACCOUNT_ID_KEY.to_owned(), account),
                    (DEFAULT_CF_ZONE_ID_KEY.to_owned(), zone),
                ]));
            }
            Err(error) => {
                prompt.message(&format!("Cloudflare check failed: {error}. Try again."))?;
            }
        }
    }
}

pub async fn configure_tunnel(prompt: &mut dyn Prompt, data: &NodeInitData) -> Result<WizardEvent> {
    let options = vec![
        "Create a new Cloudflare Tunnel automatically (Recommended)".to_owned(),
        "Reuse an existing Cloudflare Tunnel".to_owned(),
        "Configure a tunnel manually (Bring Your Own)".to_owned(),
    ];
    let choice = prompt.select("Cloudflare Tunnel setup", &options)?;
    match choice {
        0 => {
            let client = tunnel_client(data)?;
            let default = format!("{}-tunnel", data.node_name.as_deref().unwrap_or("homelab"));
            let name = prompt.text("Tunnel name", Some(&default))?;
            let created = client.create_tunnel(&name).await?;
            Ok(WizardEvent::TunnelConfigured {
                tunnel_id: created.id,
                credentials_json: created.credentials_json,
            })
        }
        1 => {
            let client = tunnel_client(data)?;
            let tunnels = client.list_tunnels().await?;
            if tunnels.is_empty() {
                anyhow::bail!("the account has no active Cloudflare Tunnels to reuse");
            }
            let labels = tunnels
                .iter()
                .map(|tunnel| format!("{} ({})", tunnel.name, tunnel.id))
                .collect::<Vec<_>>();
            let index = prompt.select("Existing tunnel", &labels)?;
            let tunnel_id = tunnels
                .get(index)
                .context("selected tunnel disappeared")?
                .id
                .clone();
            let path = prompt.text(
                "Tunnel credentials JSON (for example ./credentials.json)",
                None,
            )?;
            Ok(WizardEvent::TunnelConfigured {
                tunnel_id,
                credentials_json: read_credentials(&path)?,
            })
        }
        _ => {
            prompt.message(
                "Create a tunnel at https://one.dash.cloudflare.com/ under Networks, Tunnels, Create a tunnel, Cloudflared.",
            )?;
            let tunnel_id = prompt.text(
                &format!(
                    "{} (UUID)",
                    cloudflare_prompt_label(DEFAULT_CF_TUNNEL_ID_KEY)
                ),
                None,
            )?;
            let path = prompt.text(
                "Credentials JSON path (for example ./credentials.json)",
                None,
            )?;
            Ok(WizardEvent::TunnelConfigured {
                tunnel_id,
                credentials_json: read_credentials(&path)?,
            })
        }
    }
}

fn tunnel_client(data: &NodeInitData) -> Result<CloudflareClient> {
    let value = |key: &str| -> Result<&str> {
        data.cloudflare_credentials
            .get(key)
            .map(|value| value.as_str())
            .filter(|value| !value.trim().is_empty())
            .with_context(|| format!("missing Cloudflare credential {key}"))
    };
    Ok(CloudflareClient::new(
        value(DEFAULT_CF_API_TOKEN_KEY)?,
        value(DEFAULT_CF_ACCOUNT_ID_KEY)?,
        value(DEFAULT_CF_ZONE_ID_KEY)?,
    )?)
}

fn read_credentials(path: &str) -> Result<Zeroizing<String>> {
    let text =
        std::fs::read_to_string(path.trim()).with_context(|| format!("failed to read {path}"))?;
    let value: serde_json::Value =
        serde_json::from_str(&text).context("tunnel credentials must be JSON")?;
    for key in ["AccountTag", "TunnelSecret", "TunnelID"] {
        let present = value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .is_some_and(|value| !value.trim().is_empty());
        anyhow::ensure!(present, "tunnel credentials are missing {key}");
    }
    Ok(Zeroizing::new(text))
}
