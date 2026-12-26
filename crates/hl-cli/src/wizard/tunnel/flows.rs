//! Create, reuse, and manual tunnel setup flows.

use anyhow::{Context, Result};
use hl_core::DEFAULT_CF_TUNNEL_ID_KEY;
use hl_ingress::{CloudflareClient, TunnelSummary};
use hl_wizard::WizardEvent;

use crate::prompts::Prompt;

use super::cloudflare_prompt_label;
use super::credentials;

/// Creates a tunnel, looping through conflict choices when the name exists.
pub async fn create_tunnel_with_client(
    prompt: &mut dyn Prompt,
    client: &CloudflareClient,
    default: &str,
) -> Result<WizardEvent> {
    create_tunnel_flow(prompt, client, default).await
}

/// Lets the operator pick an existing tunnel and obtain its credentials.
pub async fn reuse_tunnel_with_client(
    prompt: &mut dyn Prompt,
    client: &CloudflareClient,
) -> Result<WizardEvent> {
    reuse_tunnel_flow(prompt, client).await
}

pub(super) async fn create_tunnel_flow(
    prompt: &mut dyn Prompt,
    client: &CloudflareClient,
    default: &str,
) -> Result<WizardEvent> {
    let mut entered_name = prompt.text("Tunnel name", Some(default))?;
    let mut conflict: Option<TunnelSummary> = None;
    loop {
        let trimmed = entered_name.trim();
        let name = if trimmed.is_empty() {
            default.to_owned()
        } else {
            trimmed.to_owned()
        };
        let existing = match conflict.take() {
            Some(tunnel) => Some(tunnel),
            None => client
                .list_tunnels()
                .await
                .context("failed to list Cloudflare Tunnels before creating one")?
                .into_iter()
                .find(|tunnel| tunnel.name.eq_ignore_ascii_case(&name)),
        };
        if let Some(tunnel) = existing {
            let choices = vec![
                "Enter a different tunnel name".to_owned(),
                format!(
                    "Reuse the existing tunnel '{}' ({})",
                    tunnel.name, tunnel.id
                ),
                format!(
                    "Delete the existing tunnel '{}' and create a new one with the same name",
                    tunnel.name
                ),
            ];
            match prompt.select(
                &format!("A Cloudflare Tunnel named '{name}' already exists"),
                &choices,
            )? {
                0 => {
                    entered_name = prompt.text("New tunnel name", Some(default))?;
                    continue;
                }
                1 => {
                    let credentials_json = credentials::resolve_reused_credentials(
                        prompt,
                        Some(client),
                        Some(&tunnel),
                        Some(&tunnel.id),
                    )
                    .await?;
                    return Ok(WizardEvent::TunnelConfigured {
                        tunnel_id: tunnel.id,
                        credentials_json,
                    });
                }
                _ => {
                    client.delete_tunnel(&tunnel.id).await.with_context(|| {
                        format!(
                            "failed to delete existing Cloudflare Tunnel '{}'",
                            tunnel.name
                        )
                    })?;
                    prompt.message(&format!(
                        "Deleted existing Cloudflare Tunnel '{}' ({}).",
                        tunnel.name, tunnel.id
                    ))?;
                }
            }
        }
        match client.create_tunnel(&name).await {
            Ok(created) => {
                return Ok(WizardEvent::TunnelConfigured {
                    tunnel_id: created.id,
                    credentials_json: created.credentials_json,
                });
            }
            Err(error) => {
                if let Ok(tunnels) = client.list_tunnels().await
                    && let Some(tunnel) = tunnels
                        .into_iter()
                        .find(|tunnel| tunnel.name.eq_ignore_ascii_case(&name))
                {
                    conflict = Some(tunnel);
                    continue;
                }
                return Err(error)
                    .with_context(|| format!("failed to create Cloudflare Tunnel '{name}'"));
            }
        }
    }
}

pub(super) async fn reuse_tunnel_flow(
    prompt: &mut dyn Prompt,
    client: &CloudflareClient,
) -> Result<WizardEvent> {
    let tunnels = client.list_tunnels().await?;
    if tunnels.is_empty() {
        anyhow::bail!("the account has no active Cloudflare Tunnels to reuse");
    }
    let labels = tunnels
        .iter()
        .map(|tunnel| format!("{} ({})", tunnel.name, tunnel.id))
        .collect::<Vec<_>>();
    let index = prompt.select("Existing tunnel", &labels)?;
    let tunnel = tunnels
        .get(index)
        .context("selected tunnel disappeared")?
        .clone();
    let credentials_json = credentials::resolve_reused_credentials(
        prompt,
        Some(client),
        Some(&tunnel),
        Some(&tunnel.id),
    )
    .await?;
    Ok(WizardEvent::TunnelConfigured {
        tunnel_id: tunnel.id,
        credentials_json,
    })
}

pub(super) async fn manual_tunnel_flow(prompt: &mut dyn Prompt) -> Result<WizardEvent> {
    prompt.message(
        "Create a tunnel at https://one.dash.cloudflare.com/ under Networks, Tunnels, Create a tunnel, Cloudflared.",
    )?;
    let tunnel_id = loop {
        let entered = prompt.text(
            &format!(
                "{} (UUID)",
                cloudflare_prompt_label(DEFAULT_CF_TUNNEL_ID_KEY)
            ),
            None,
        )?;
        let trimmed = entered.trim();
        if !trimmed.is_empty() {
            break trimmed.to_owned();
        }
        prompt.message("Tunnel ID cannot be empty. Try again.")?;
    };
    let credentials_json =
        credentials::resolve_reused_credentials(prompt, None, None, Some(&tunnel_id)).await?;
    Ok(WizardEvent::TunnelConfigured {
        tunnel_id,
        credentials_json,
    })
}
