use anyhow::Result;
use axum::Router;
use axum::response::Json;
use axum::routing::any;
use hl_ingress::{CloudflareClient, IngressProvider};
use serde_json::{Value, json};

async fn spawn_router(app: Router) -> Result<(String, tokio::task::JoinHandle<()>)> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok((format!("http://{address}"), handle))
}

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
    let client = CloudflareClient::new("token", "account", "zone")?.with_base_url(base);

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

async fn tunnel_config_endpoint() -> Json<Value> {
    Json(json!({
        "success": true,
        "result": {
            "config": {
                "ingress": [
                    { "hostname": "app.example.com", "service": "https://traefik:443" },
                    { "service": "http_status:404" }
                ]
            }
        }
    }))
}

async fn dns_endpoint(request: axum::extract::Request) -> Json<Value> {
    let query = request.uri().query().unwrap_or_default();
    assert!(
        !query.contains("type="),
        "DNS listing must include A and AAAA collisions: {query}"
    );
    Json(json!({
        "success": true,
        "result": [{
            "id": "record-a",
            "name": "app.example.com",
            "content": "203.0.113.10",
            "type": "A",
            "proxied": true
        }]
    }))
}

#[tokio::test]
async fn get_tunnel_config_unwraps_the_nested_result_config() -> Result<()> {
    let app = Router::new().fallback(any(tunnel_config_endpoint));
    let (base, server) = spawn_router(app).await?;
    let client = CloudflareClient::new("token", "account", "zone")?.with_base_url(base);

    let config = client
        .get_tunnel_config("tunnel-123")
        .await?
        .ok_or_else(|| anyhow::anyhow!("expected a tunnel configuration"))?;
    assert_eq!(config.config.ingress.len(), 2);
    assert_eq!(
        config.config.ingress[0].hostname.as_deref(),
        Some("app.example.com")
    );
    server.abort();
    Ok(())
}

#[tokio::test]
async fn list_dns_records_does_not_filter_by_cname() -> Result<()> {
    let app = Router::new().fallback(any(dns_endpoint));
    let (base, server) = spawn_router(app).await?;
    let client = CloudflareClient::new("token", "account", "zone")?.with_base_url(base);

    let records = client.list_dns_records().await?;
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].record_type, "A");
    server.abort();
    Ok(())
}

async fn token_and_delete_endpoint(request: axum::extract::Request) -> Json<Value> {
    let path = request.uri().path();
    if path.ends_with("/token") {
        return Json(json!({
            "success": true,
            "result": "eyJhIjoiYWNjb3VudCIsInQiOiJ0dW5uZWwtMTIzIiwicyI6InNlY3JldCJ9"
        }));
    }
    if request.method() == axum::http::Method::DELETE {
        return Json(json!({ "success": true, "result": {} }));
    }
    Json(json!({
        "success": true,
        "result": [{ "id": "tunnel-a", "name": "alpha", "remote_config": true }]
    }))
}

#[tokio::test]
async fn tunnel_token_fetch_delete_and_connector_token_conversion() -> Result<()> {
    let app = Router::new().fallback(any(token_and_delete_endpoint));
    let (base, server) = spawn_router(app).await?;
    let client = CloudflareClient::new("token", "account", "zone")?.with_base_url(base);

    let tunnels = client.list_tunnels().await?;
    assert_eq!(tunnels[0].remote_config, Some(true));
    let token = client.get_tunnel_token("tunnel-123").await?;
    let credentials = hl_ingress::credentials_from_connector_token(token.as_str())?;
    let parsed: Value = serde_json::from_str(&credentials)?;
    assert_eq!(parsed["AccountTag"], "account");
    assert_eq!(parsed["TunnelSecret"], "secret");
    assert_eq!(parsed["TunnelID"], "tunnel-123");

    client.delete_tunnel("tunnel-123").await?;
    assert!(hl_ingress::credentials_from_connector_token("not-base64!").is_err());
    assert!(hl_ingress::credentials_from_connector_token("YWI=Y2Q=").is_err());
    assert!(hl_ingress::credentials_from_connector_token("").is_err());
    server.abort();
    Ok(())
}
