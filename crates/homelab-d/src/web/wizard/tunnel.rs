//! Cloudflare Tunnel helpers for the web wizard: session-scoped API client,
//! credential validation, and the reuse-mode tunnel listing endpoint.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use hl_core::{DEFAULT_CF_ACCOUNT_ID_KEY, DEFAULT_CF_API_TOKEN_KEY, DEFAULT_CF_ZONE_ID_KEY};
use hl_ingress::CloudflareClient;
use hl_wizard::WizardEngine;
use serde_json::{Value, json};

use crate::clock::now_unix;
use crate::context::DaemonContext;
use crate::web::{ApiError, WebState};

/// Lists active Cloudflare Tunnels for the session's account so the console
/// can offer reuse-mode selection. Only ids and names are returned; no
/// credentials or tokens leave the daemon.
pub(crate) async fn tunnel_list(
    State(state): State<Arc<WebState>>,
    RoutePath(id): RoutePath<String>,
) -> Result<Json<Value>, ApiError> {
    let client = {
        let mut guard = state.wizards.lock().await;
        let engine = guard
            .get_mut(&id, now_unix())
            .ok_or_else(|| ApiError::not_found(format!("wizard session '{id}' is not active")))?;
        session_tunnel_client(engine, &state.context)?
    };
    let tunnels = client.list_tunnels().await.map_err(|error| {
        ApiError::bad_request(format!("Cloudflare tunnel list failed: {error}"))
    })?;
    let entries: Vec<Value> = tunnels
        .iter()
        .map(|tunnel| json!({ "id": tunnel.id, "name": tunnel.name }))
        .collect();
    Ok(Json(json!({ "tunnels": entries })))
}

/// Builds a Cloudflare client from the tunnel session's stored credentials,
/// the same source `hl-cli` uses before creating or listing tunnels.
pub(super) fn session_tunnel_client(
    engine: &WizardEngine,
    context: &DaemonContext,
) -> Result<CloudflareClient, ApiError> {
    let data = engine
        .session()
        .node_data()
        .ok_or_else(|| ApiError::bad_request("not an init-node wizard session"))?;
    let value = |key: &str| -> Result<String, ApiError> {
        data.cloudflare_credentials
            .get(key)
            .map(|value| value.trim().to_owned())
            .filter(|value| !value.is_empty())
            .ok_or_else(|| ApiError::bad_request(format!("missing Cloudflare credential {key}")))
    };
    Ok(context.cloudflare_client(
        value(DEFAULT_CF_API_TOKEN_KEY)?,
        value(DEFAULT_CF_ACCOUNT_ID_KEY)?,
        value(DEFAULT_CF_ZONE_ID_KEY)?,
    ))
}

/// Trims and requires a non-empty tunnel id, matching the engine gate.
pub(super) fn require_tunnel_id(tunnel_id: &str) -> Result<String, ApiError> {
    let trimmed = tunnel_id.trim();
    if trimmed.is_empty() {
        return Err(ApiError::bad_request("Cloudflare Tunnel ID is required"));
    }
    Ok(trimmed.to_owned())
}

/// Validates a credentials document the same way the CLI `read_credentials`
/// does: JSON with non-empty AccountTag, TunnelSecret, and TunnelID strings.
pub(super) fn validate_credentials(credentials_json: &str) -> Result<(), ApiError> {
    let parsed: Value = serde_json::from_str(credentials_json)
        .map_err(|_| ApiError::bad_request("tunnel credentials must be JSON"))?;
    for key in ["AccountTag", "TunnelSecret", "TunnelID"] {
        let present = parsed
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|value| !value.trim().is_empty());
        if !present {
            return Err(ApiError::bad_request(format!(
                "tunnel credentials are missing {key}"
            )));
        }
    }
    Ok(())
}

/// Default tunnel name for create mode: the node name with a `-tunnel`
/// suffix, mirroring the CLI fallback when no name is supplied.
pub(super) fn default_tunnel_name(engine: &WizardEngine) -> String {
    format!(
        "{}-tunnel",
        engine
            .session()
            .node_data()
            .and_then(|data| data.node_name.as_deref())
            .unwrap_or("homelab")
    )
}
