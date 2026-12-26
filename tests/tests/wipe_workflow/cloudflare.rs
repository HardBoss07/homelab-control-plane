//! Opt-in Cloudflare cleanup during wipe, exercised against an offline mock.

use std::sync::{Arc, Mutex};

use anyhow::Result;
use axum::Router;
use axum::extract::State;
use axum::http::{Method, StatusCode};
use axum::response::IntoResponse;
use axum::routing::any;
use hl_cli::wipe::{WipeOptions, cleanup_layout, cleanup_with_client};
use hl_core::Manifest;
use hl_ingress::CloudflareClient;
use hl_secrets::{VaultData, VaultIdentity};
use homelab_tests::TestEnv;
use serde_json::json;

use super::common::{MANIFEST, MockHost, TestPrompt, populated_tree};

async fn spawn_api() -> Result<(String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>)> {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let app = Router::new()
        .fallback(any(mock_cloudflare))
        .with_state(calls.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok((format!("http://{address}"), calls, handle))
}

async fn mock_cloudflare(
    State(calls): State<Arc<Mutex<Vec<String>>>>,
    request: axum::extract::Request,
) -> impl IntoResponse {
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    if let Ok(mut calls) = calls.lock() {
        calls.push(format!("{} {path}", method.as_str()));
    }
    if method == Method::DELETE {
        return (
            StatusCode::OK,
            axum::Json(json!({ "success": true, "result": {} })),
        );
    }
    let result = if path.ends_with("/access/apps") {
        json!([
            { "id": "app-managed", "name": "homelab-admin-console", "domain": "control.example.com" },
            { "id": "app-manual", "name": "manual-app", "domain": "manual.example.com" }
        ])
    } else if path.ends_with("/dns_records") {
        json!([
            {
                "id": "dns-current",
                "name": "app.example.com",
                "content": "tunnel-123.cfargotunnel.com",
                "type": "CNAME",
                "proxied": true
            },
            {
                "id": "dns-stale",
                "name": "old.example.com",
                "content": "tunnel-123.cfargotunnel.com",
                "type": "CNAME",
                "proxied": true
            },
            {
                "id": "dns-unrelated",
                "name": "other.example.org",
                "content": "other-tunnel.cfargotunnel.com",
                "type": "CNAME",
                "proxied": true
            },
            {
                "id": "dns-repurposed",
                "name": "control.example.com",
                "content": "repurposed.example.net",
                "type": "CNAME",
                "proxied": false
            }
        ])
    } else {
        json!([])
    };
    (
        StatusCode::OK,
        axum::Json(json!({ "success": true, "result": result })),
    )
}

#[tokio::test]
async fn cleanup_deletes_managed_access_dns_and_tunnel_only() -> Result<()> {
    let manifest = Manifest::from_toml_str(MANIFEST)?;
    let (base, calls, server) = spawn_api().await?;
    let client = CloudflareClient::new("token", "account", "zone")?.with_base_url(base);

    let report = cleanup_with_client(&manifest, &client, "tunnel-123").await;
    assert!(report.failures.is_empty(), "{:?}", report.failures);
    assert!(
        report
            .removed
            .iter()
            .any(|line| line.contains("homelab-admin-console"))
    );
    assert!(
        report
            .removed
            .iter()
            .any(|line| line.contains("app.example.com"))
    );
    assert!(
        report
            .removed
            .iter()
            .any(|line| line.contains("old.example.com"))
    );
    assert!(
        report
            .removed
            .iter()
            .any(|line| line.contains("Cloudflare Tunnel tunnel-123"))
    );

    let recorded = calls
        .lock()
        .map_err(|error| anyhow::anyhow!("{error}"))?
        .clone();
    assert!(recorded.contains(&"DELETE /accounts/account/access/apps/app-managed".to_owned()));
    assert!(!recorded.contains(&"DELETE /accounts/account/access/apps/app-manual".to_owned()));
    assert!(recorded.contains(&"DELETE /zones/zone/dns_records/dns-current".to_owned()));
    assert!(recorded.contains(&"DELETE /zones/zone/dns_records/dns-stale".to_owned()));
    assert!(!recorded.contains(&"DELETE /zones/zone/dns_records/dns-unrelated".to_owned()));
    assert!(!recorded.contains(&"DELETE /zones/zone/dns_records/dns-repurposed".to_owned()));
    assert!(
        report
            .skipped
            .iter()
            .any(|line| line.contains("control.example.com")
                && line.contains("repurposed.example.net")),
        "{:?}",
        report.skipped
    );
    let conn_index = recorded
        .iter()
        .position(|call| call == "DELETE /accounts/account/cfd_tunnel/tunnel-123/connections")
        .ok_or_else(|| anyhow::anyhow!("missing tunnel connection cleanup call: {recorded:?}"))?;
    let tunnel_index = recorded
        .iter()
        .position(|call| call == "DELETE /accounts/account/cfd_tunnel/tunnel-123")
        .ok_or_else(|| anyhow::anyhow!("missing tunnel delete call: {recorded:?}"))?;
    assert!(
        conn_index < tunnel_index,
        "connections must be cleared before deleting the tunnel: {recorded:?}"
    );

    server.abort();
    Ok(())
}

#[tokio::test]
async fn cleanup_reports_missing_vault_credentials_without_network() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    std::fs::write(layout.manifest_path(), MANIFEST)?;
    let mut vault = VaultData::new();
    vault.set_admin("CF_ACCOUNT_ID", "account");
    vault.set_admin("CF_ZONE_ID", "zone");
    hl_secrets::save_vault(layout, &identity, &vault)?;

    let report = cleanup_layout(layout).await;
    assert!(
        report
            .failures
            .iter()
            .any(|line| line.contains("missing Cloudflare credential(s)")
                && line.contains("CF_API_TOKEN")),
        "{:?}",
        report.failures
    );
    assert!(report.removed.is_empty());
    Ok(())
}

#[tokio::test]
async fn wipe_cloudflare_opt_in_defaults_to_no() -> Result<()> {
    let env = TestEnv::new()?;
    populated_tree(env.layout().root())?;
    let mut host = MockHost::default();
    let mut prompt = TestPrompt::interactive();
    prompt.texts.push_back("WIPE node-a".to_owned());
    prompt.confirms.push_back(false);
    prompt.confirms.push_back(true);
    prompt.confirms.push_back(false);

    let report =
        hl_cli::wipe::run(env.layout(), &mut prompt, WipeOptions::default(), &mut host).await?;
    assert!(report.cloudflare.is_none());
    let opt_in = prompt
        .confirm_defaults
        .iter()
        .find(|(label, _)| label.contains("delete the Cloudflare Tunnel"))
        .ok_or_else(|| anyhow::anyhow!("missing Cloudflare opt-in prompt"))?;
    assert!(!opt_in.1, "Cloudflare cleanup must default to No");
    assert!(!env.layout().config_dir().exists());
    Ok(())
}

#[tokio::test]
async fn wipe_with_flag_attempts_cloudflare_and_continues_after_failure() -> Result<()> {
    let env = TestEnv::new()?;
    populated_tree(env.layout().root())?;
    let mut host = MockHost::default();
    let mut prompt = TestPrompt::interactive();
    prompt.texts.push_back("WIPE node-a".to_owned());
    prompt.confirms.push_back(true);

    let options = WipeOptions {
        dry_run: false,
        include_volumes: false,
        delete_cloudflare: true,
        confirm: None,
        acknowledged: false,
    };
    let report = hl_cli::wipe::run(env.layout(), &mut prompt, options, &mut host).await?;
    let cloudflare = report
        .cloudflare
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("flag must run Cloudflare cleanup"))?;
    assert!(!cloudflare.failures.is_empty());
    assert!(
        cloudflare
            .failures
            .iter()
            .any(|line| line.contains("age identity")),
        "{:?}",
        cloudflare.failures
    );
    assert!(!env.layout().secrets_dir().exists());
    assert!(!env.layout().config_dir().exists());
    assert!(
        prompt
            .messages
            .iter()
            .any(|line| line.contains("Cloudflare cleanup"))
    );
    Ok(())
}
