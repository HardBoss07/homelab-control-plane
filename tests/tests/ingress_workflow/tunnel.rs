use anyhow::Result;
use axum::Router;
use axum::routing::any;
use hl_ingress::CloudflareClient;
use serde_json::{Value, json};

async fn spawn_api() -> Result<(String, tokio::task::JoinHandle<()>)> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let app = Router::new().fallback(any(handle));
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok((format!("http://{address}"), handle))
}

async fn handle(request: axum::extract::Request) -> axum::Json<Value> {
    if request.method() == axum::http::Method::POST {
        return axum::Json(json!({ "result": { "id": "tunnel-created" } }));
    }
    axum::Json(json!({
        "result": [
            { "id": "tunnel-a", "name": "alpha" },
            { "id": "tunnel-b", "name": "beta" }
        ]
    }))
}

#[tokio::test]
async fn create_tunnel_builds_credentials_and_lists_tunnels() -> Result<()> {
    let (base, server) = spawn_api().await?;
    let client = CloudflareClient::new("token", "account", "zone").with_base_url(base);

    let created = client.create_tunnel("node-tunnel").await?;
    assert_eq!(created.id, "tunnel-created");
    assert_eq!(created.name, "node-tunnel");
    let parsed: Value = serde_json::from_str(&created.credentials_json)?;
    assert_eq!(parsed["AccountTag"], "account");
    assert_eq!(parsed["TunnelID"], "tunnel-created");
    let secret = parsed["TunnelSecret"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("missing TunnelSecret"))?;
    assert_eq!(secret.len(), 44, "32 bytes encode to 44 base64 characters");
    assert!(secret.ends_with('='));

    let tunnels = client.list_tunnels().await?;
    assert_eq!(tunnels.len(), 2);
    assert_eq!(tunnels[1].name, "beta");
    assert_eq!(tunnels[0].id, "tunnel-a");

    server.abort();
    Ok(())
}
