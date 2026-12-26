//! Cloudflare tunnel conflict handling and credential acquisition.

use std::sync::{Arc, Mutex};

use anyhow::Result;
use axum::Router;
use axum::extract::State;
use axum::http::{Method, StatusCode};
use axum::response::IntoResponse;
use axum::routing::any;
use hl_cli::wizard::tunnel::{
    create_tunnel_with_client, parse_credentials_input, read_credentials, reuse_tunnel_with_client,
};
use hl_ingress::CloudflareClient;
use hl_wizard::WizardEvent;
use serde_json::{Value, json};
use tempfile::TempDir;

use super::common::{Reply, ScriptedPrompt};

const TOKEN: &str = "eyJhIjoiYWNjb3VudCIsInQiOiJ0dW5uZWwtMTIzIiwicyI6InNlY3JldCJ9";

#[derive(Default)]
struct MockState {
    tunnels: Mutex<Vec<Value>>,
    calls: Mutex<Vec<String>>,
    token: Option<String>,
}

async fn spawn(state: Arc<MockState>) -> Result<(String, tokio::task::JoinHandle<()>)> {
    let app = Router::new()
        .fallback(any(mock_cloudflare))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok((format!("http://{address}"), handle))
}

async fn mock_cloudflare(
    State(state): State<Arc<MockState>>,
    request: axum::extract::Request,
) -> impl IntoResponse {
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    if let Ok(mut calls) = state.calls.lock() {
        calls.push(format!("{} {path}", method.as_str()));
    }
    if method == Method::DELETE {
        if !path.ends_with("/connections")
            && let (Ok(mut tunnels), Some(id)) = (state.tunnels.lock(), path.rsplit('/').next())
        {
            tunnels.retain(|tunnel| tunnel["id"].as_str() != Some(id));
        }
        return (
            StatusCode::OK,
            axum::Json(json!({ "success": true, "result": {} })),
        );
    }
    if method == Method::POST {
        return (
            StatusCode::OK,
            axum::Json(json!({ "success": true, "result": { "id": "t-new" } })),
        );
    }
    if path.ends_with("/token") {
        if let Some(token) = &state.token {
            return (
                StatusCode::OK,
                axum::Json(json!({ "success": true, "result": token })),
            );
        }
        return (
            StatusCode::BAD_REQUEST,
            axum::Json(json!({
                "success": false,
                "errors": [{ "message": "token unavailable" }]
            })),
        );
    }
    let tunnels = state
        .tunnels
        .lock()
        .map(|guard| guard.clone())
        .unwrap_or_default();
    (
        StatusCode::OK,
        axum::Json(json!({ "success": true, "result": tunnels })),
    )
}

fn client(base: String) -> Result<CloudflareClient> {
    Ok(CloudflareClient::new("token", "account", "zone")?.with_base_url(base))
}

#[test]
fn credential_parser_accepts_json_and_connector_tokens() -> Result<()> {
    let json = r#"{"AccountTag":"account","TunnelSecret":"secret","TunnelID":"tunnel-1"}"#;
    let parsed = parse_credentials_input(json)?;
    assert!(parsed.contains("tunnel-1"));
    let from_token = parse_credentials_input(TOKEN)?;
    let value: Value = serde_json::from_str(&from_token)?;
    assert_eq!(value["AccountTag"], "account");
    assert_eq!(value["TunnelID"], "tunnel-123");
    assert_eq!(value["TunnelSecret"], "secret");
    assert!(parse_credentials_input("not-a-token").is_err());
    assert!(parse_credentials_input("   ").is_err());
    Ok(())
}

#[test]
fn credentials_file_requires_complete_json() -> Result<()> {
    let dir = TempDir::new()?;
    let path = dir.path().join("credentials.json");
    std::fs::write(
        &path,
        r#"{"AccountTag":"account","TunnelSecret":"secret","TunnelID":"tunnel-1"}"#,
    )?;
    let loaded = read_credentials(&path.to_string_lossy())?;
    assert!(loaded.contains("AccountTag"));
    std::fs::write(&path, r#"{"AccountTag":"account"}"#)?;
    let error =
        read_credentials(&path.to_string_lossy()).expect_err("incomplete credentials must fail");
    assert!(error.to_string().contains("TunnelSecret"));
    Ok(())
}

#[tokio::test]
async fn existing_tunnel_conflict_offers_delete_and_recreate() -> Result<()> {
    let state = Arc::new(MockState {
        tunnels: Mutex::new(vec![json!({
            "id": "t-old",
            "name": "taken",
            "remote_config": false
        })]),
        ..MockState::default()
    });
    let (base, server) = spawn(state.clone()).await?;
    let client = client(base)?;
    let mut prompt = ScriptedPrompt::new(vec![Reply::Text("taken".to_owned()), Reply::Select(2)]);
    let event = create_tunnel_with_client(&mut prompt, &client, "node-tunnel").await?;
    match event {
        WizardEvent::TunnelConfigured { tunnel_id, .. } => assert_eq!(tunnel_id, "t-new"),
        other => anyhow::bail!("unexpected event {other:?}"),
    }
    assert!(
        prompt
            .messages()
            .contains("Deleted existing Cloudflare Tunnel 'taken'")
    );
    let calls = state
        .calls
        .lock()
        .map_err(|error| anyhow::anyhow!("{error}"))?
        .clone();
    let conn_index = calls
        .iter()
        .position(|call| call == "DELETE /accounts/account/cfd_tunnel/t-old/connections")
        .ok_or_else(|| anyhow::anyhow!("missing tunnel connection cleanup call: {calls:?}"))?;
    let tunnel_index = calls
        .iter()
        .position(|call| call == "DELETE /accounts/account/cfd_tunnel/t-old")
        .ok_or_else(|| anyhow::anyhow!("missing tunnel delete call: {calls:?}"))?;
    assert!(
        conn_index < tunnel_index,
        "connections must be cleared before deleting the tunnel: {calls:?}"
    );
    assert!(
        calls
            .iter()
            .any(|call| call.starts_with("POST /accounts/account/cfd_tunnel"))
    );
    server.abort();
    Ok(())
}

#[tokio::test]
async fn existing_tunnel_conflict_can_choose_a_different_name() -> Result<()> {
    let state = Arc::new(MockState {
        tunnels: Mutex::new(vec![json!({
            "id": "t-old",
            "name": "taken",
            "remote_config": false
        })]),
        ..MockState::default()
    });
    let (base, server) = spawn(state.clone()).await?;
    let client = client(base)?;
    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Text("taken".to_owned()),
        Reply::Select(0),
        Reply::Text("fresh".to_owned()),
    ]);
    let event = create_tunnel_with_client(&mut prompt, &client, "node-tunnel").await?;
    match event {
        WizardEvent::TunnelConfigured { tunnel_id, .. } => assert_eq!(tunnel_id, "t-new"),
        other => anyhow::bail!("unexpected event {other:?}"),
    }
    server.abort();
    Ok(())
}

#[tokio::test]
async fn conflict_can_reuse_remote_tunnel_without_local_credentials_file() -> Result<()> {
    let state = Arc::new(MockState {
        tunnels: Mutex::new(vec![json!({
            "id": "tunnel-123",
            "name": "taken",
            "remote_config": true
        })]),
        token: Some(TOKEN.to_owned()),
        ..MockState::default()
    });
    let (base, server) = spawn(state.clone()).await?;
    let client = client(base)?;
    let mut prompt = ScriptedPrompt::new(vec![Reply::Text("taken".to_owned()), Reply::Select(1)]);
    let event = create_tunnel_with_client(&mut prompt, &client, "node-tunnel").await?;
    match event {
        WizardEvent::TunnelConfigured {
            tunnel_id,
            credentials_json,
        } => {
            assert_eq!(tunnel_id, "tunnel-123");
            assert!(credentials_json.contains("account"));
        }
        other => anyhow::bail!("unexpected event {other:?}"),
    }
    assert!(prompt.messages().contains("Fetched the connector token"));
    let calls = state
        .calls
        .lock()
        .map_err(|error| anyhow::anyhow!("{error}"))?
        .clone();
    assert!(calls.contains(&"GET /accounts/account/cfd_tunnel/tunnel-123/token".to_owned()));
    assert!(!calls.iter().any(|call| call.starts_with("POST")));
    server.abort();
    Ok(())
}

#[tokio::test]
async fn locally_managed_reuse_offers_masked_paste_instead_of_file() -> Result<()> {
    let state = Arc::new(MockState {
        tunnels: Mutex::new(vec![json!({
            "id": "tunnel-123",
            "name": "existing",
            "remote_config": false
        })]),
        ..MockState::default()
    });
    let (base, server) = spawn(state.clone()).await?;
    let client = client(base)?;
    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(0),
        Reply::Select(0),
        Reply::Password(TOKEN.to_owned()),
    ]);
    let event = reuse_tunnel_with_client(&mut prompt, &client).await?;
    match event {
        WizardEvent::TunnelConfigured {
            tunnel_id,
            credentials_json,
        } => {
            assert_eq!(tunnel_id, "tunnel-123");
            assert!(credentials_json.contains("TunnelSecret"));
        }
        other => anyhow::bail!("unexpected event {other:?}"),
    }
    let calls = state
        .calls
        .lock()
        .map_err(|error| anyhow::anyhow!("{error}"))?
        .clone();
    assert!(!calls.iter().any(|call| call.ends_with("/token")));
    server.abort();
    Ok(())
}

#[tokio::test]
async fn locally_managed_reuse_rejects_mismatched_tunnel_id_and_reprompts() -> Result<()> {
    let state = Arc::new(MockState {
        tunnels: Mutex::new(vec![json!({
            "id": "tunnel-123",
            "name": "existing",
            "remote_config": false
        })]),
        ..MockState::default()
    });
    let (base, server) = spawn(state.clone()).await?;
    let client = client(base)?;
    let wrong_json = r#"{"AccountTag":"account","TunnelSecret":"secret","TunnelID":"wrong-id"}"#;
    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(0),
        Reply::Select(0),
        Reply::Password(wrong_json.to_owned()),
        Reply::Select(0),
        Reply::Password(TOKEN.to_owned()),
    ]);
    let event = reuse_tunnel_with_client(&mut prompt, &client).await?;
    match event {
        WizardEvent::TunnelConfigured { tunnel_id, .. } => assert_eq!(tunnel_id, "tunnel-123"),
        other => anyhow::bail!("unexpected event {other:?}"),
    }
    assert!(
        prompt
            .messages()
            .contains("does not match expected tunnel 'tunnel-123'")
    );
    server.abort();
    Ok(())
}
