use std::collections::BTreeMap;

use anyhow::{Context, Result};
use hl_core::terminal_config::TAG_RECOMMENDED;
use hl_core::{
    DEFAULT_CF_ACCOUNT_ID_KEY, DEFAULT_CF_API_TOKEN_KEY, DEFAULT_CF_TUNNEL_ID_KEY,
    DEFAULT_CF_ZONE_ID_KEY,
};
use hl_ingress::CloudflareClient;
use hl_wizard::{NodeInitData, WizardEvent};

use crate::prompts::{Prompt, validators};

mod credentials;
mod flows;
pub use credentials::{parse_credentials_input, read_credentials, validate_tunnel_id_match};
pub use flows::{create_tunnel_with_client, reuse_tunnel_with_client};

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
        let token = prompt.password(&format!(
            "{} (input hidden)",
            cloudflare_prompt_label(DEFAULT_CF_API_TOKEN_KEY)
        ))?;
        let account = prompt.text_input(
            &cloudflare_prompt_label(DEFAULT_CF_ACCOUNT_ID_KEY),
            None,
            None,
            Some(validators::nonempty),
        )?;
        let zone = prompt.text_input(
            &cloudflare_prompt_label(DEFAULT_CF_ZONE_ID_KEY),
            None,
            None,
            Some(validators::nonempty),
        )?;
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
                prompt.reject(&format!("Cloudflare check failed: {error}"))?;
            }
        }
    }
}

pub async fn configure_tunnel(prompt: &mut dyn Prompt, data: &NodeInitData) -> Result<WizardEvent> {
    let options = vec![
        format!("Create a new Cloudflare Tunnel automatically {TAG_RECOMMENDED}"),
        "Reuse an existing Cloudflare Tunnel".to_owned(),
        "Configure a tunnel manually (Bring Your Own)".to_owned(),
    ];
    let choice = prompt.select("Cloudflare Tunnel setup", &options)?;
    match choice {
        0 => {
            let client = tunnel_client(data)?;
            let default = format!("{}-tunnel", data.node_name.as_deref().unwrap_or("homelab"));
            flows::create_tunnel_flow(prompt, &client, &default).await
        }
        1 => {
            let client = tunnel_client(data)?;
            flows::reuse_tunnel_flow(prompt, &client).await
        }
        _ => flows::manual_tunnel_flow(prompt).await,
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
