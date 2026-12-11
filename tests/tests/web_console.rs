//! Operator console JSON endpoints: wizard sessions, logs, and TOTP rollback.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use futures_util::StreamExt;
use hl_core::{
    BuildMode, Exposure, IngressConfig, Manifest, NodeConfig, PathLayout, RouteConfig, SourceType,
    StackConfig,
};
use hl_secrets::{TotpSeed, VaultData, VaultIdentity};
use homelab_d::{
    DaemonContext, DaemonResult, DaemonState, DeployOutcome, DeploymentRecord, StackDeployer,
    TriggerSource, WebState, clock::now_unix,
};
use homelab_tests::TestEnv;
use serde_json::{Value, json};
use tower::ServiceExt;

#[derive(Debug, Default)]
struct ImageDeployer {
    images: Mutex<Vec<String>>,
}

#[async_trait]
impl StackDeployer for ImageDeployer {
    async fn deploy(
        &self,
        _layout: &PathLayout,
        _stack_name: &str,
        stack: &StackConfig,
    ) -> DaemonResult<DeployOutcome> {
        let image = stack.image.clone().unwrap_or_default();
        if let Ok(mut images) = self.images.lock() {
            images.push(image.clone());
        }
        Ok(DeployOutcome {
            image,
            digest: "sha256:next".to_owned(),
        })
    }
}

fn manifest() -> Manifest {
    let mut stacks = BTreeMap::new();
    stacks.insert(
        "web_app".to_owned(),
        StackConfig {
            source_type: SourceType::Git,
            repo: Some("https://github.com/owner/web-app.git".to_owned()),
            branch: Some("main".to_owned()),
            preset: None,
            image: Some("ghcr.io/owner/web-app:latest".to_owned()),
            build_mode: BuildMode::Ghcr,
            auto_deploy: true,
            secrets: Vec::new(),
            volumes: Vec::new(),
            routes: vec![RouteConfig {
                subdomain: "app".to_owned(),
                path_prefix: None,
                priority: None,
                exposure: Exposure::Tailscale,
                service: "web".to_owned(),
                port: 8080,
            }],
            backup: None,
        },
    );
    Manifest {
        node: NodeConfig {
            name: "node".to_owned(),
            domain: "example.com".to_owned(),
            tailscale_ip: "100.64.0.1".to_owned(),
            proxy_network: "proxy-net".to_owned(),
        },
        ingress: IngressConfig {
            provider: "cloudflare".to_owned(),
            cf_api_token_key: "CF_API_TOKEN".to_owned(),
            cf_account_id_key: "CF_ACCOUNT_ID".to_owned(),
            cf_zone_id_key: "CF_ZONE_ID".to_owned(),
            cf_tunnel_id_key: "CF_TUNNEL_ID".to_owned(),
            reconcile_interval_secs: 3_600,
        },
        backup: None,
        stacks,
    }
}

fn app(context: DaemonContext) -> Router {
    homelab_d::web_router(Arc::new(WebState::with_token(
        Arc::new(context),
        "test-token",
    )))
}

fn request(
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Result<Request<Body>> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    match body {
        Some(body) => Ok(builder
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))?),
        None => Ok(builder.body(Body::empty())?),
    }
}

async fn call(app: &Router, request: Request<Body>) -> Result<(StatusCode, Value)> {
    let response = app.clone().oneshot(request).await?;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Ok((status, value))
}

fn context(env: &TestEnv, deployer: Arc<ImageDeployer>) -> Result<DaemonContext> {
    Ok(DaemonContext::new(
        env.layout().clone(),
        manifest(),
        deployer,
    )?)
}

#[tokio::test]
async fn wizard_requires_bearer_and_journals_each_step() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, _) = call(&app, request("GET", "/api/wizard/missing", None, None)?).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, started) = call(
        &app,
        request(
            "POST",
            "/api/wizard",
            Some("test-token"),
            Some(json!({ "flow": "init" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(started["step"], "node-identity");
    let id = started["session_id"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("session id missing"))?;

    let (status, advanced) = call(
        &app,
        request(
            "POST",
            &format!("/api/wizard/{id}/input"),
            Some("test-token"),
            Some(json!({ "NodeIdentity": { "name": "node" } })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(advanced["step"], "root-domain");

    let (status, aborted) = call(
        &app,
        request(
            "POST",
            &format!("/api/wizard/{id}/abort"),
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(aborted["discarded"], true);
    assert!(hl_wizard::list_pending_transactions(env.layout())?.is_empty());
    Ok(())
}

#[tokio::test]
async fn rollback_requires_valid_totp_and_audits_actor() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    let seed = TotpSeed::generate();
    hl_secrets::store_totp(layout, &identity, &seed)?;
    std::fs::write(layout.manifest_path(), manifest().to_toml_string()?)?;

    let mut state = DaemonState::load(layout)?;
    state.save_deployment(
        layout,
        "web_app",
        DeploymentRecord {
            image: "ghcr.io/owner/old:latest".to_owned(),
            digest: "sha256:old".to_owned(),
            timestamp: 1,
            trigger: TriggerSource::Manual,
        },
    )?;
    state.save_deployment(
        layout,
        "web_app",
        DeploymentRecord {
            image: "ghcr.io/owner/new:latest".to_owned(),
            digest: "sha256:new".to_owned(),
            timestamp: 2,
            trigger: TriggerSource::Manual,
        },
    )?;

    let deployer = Arc::new(ImageDeployer::default());
    let app = app(context(&env, deployer.clone())?);

    let (status, _) = call(
        &app,
        request(
            "POST",
            "/api/rollback/web_app",
            Some("test-token"),
            Some(json!({ "code": "000000" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let code = seed.generate_code(&manifest().node.name, "admin", now_unix())?;
    let mut builder = request(
        "POST",
        "/api/rollback/web_app",
        Some("test-token"),
        Some(json!({ "code": code })),
    )?;
    builder
        .headers_mut()
        .insert("x-homelab-actor", "alice".parse()?);
    let (status, body) = call(&app, builder).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["rollback"], true);
    assert_eq!(body["actor"], "alice");
    assert_eq!(body["image"], "ghcr.io/owner/old@sha256:old");

    let audit = homelab_d::AuditLogger::for_layout(layout).read_all()?;
    let event = audit
        .iter()
        .find(|event| event.kind == homelab_d::AuditKind::Rollback)
        .ok_or_else(|| anyhow::anyhow!("rollback audit event missing"))?;
    assert_eq!(event.actor.as_deref(), Some("alice"));
    Ok(())
}

#[tokio::test]
async fn log_snapshot_redacts_vault_secret_values() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut vault = VaultData::new();
    vault.set_stack_secret("web_app", "API_TOKEN", "hunter2-secret");
    let context = context(&env, Arc::new(ImageDeployer::default()))?.with_vault(vault);
    let logs = layout.runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    std::fs::write(
        logs.join("web_app.log"),
        "2026-01-01T00:00:00Z INFO upstream rejected token=hunter2-secret\n",
    )?;

    let (status, body) = call(
        &app(context),
        request(
            "GET",
            "/api/logs?stack=web_app&level=INFO",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let line = body["lines"][0]["message"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("log message missing"))?;
    assert!(!line.contains("hunter2-secret"));
    assert!(line.contains("[REDACTED]"));
    Ok(())
}

async fn read_until(
    stream: &mut axum::body::BodyDataStream,
    seen: &mut String,
    needle: &str,
) -> Result<()> {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !seen.contains(needle) {
            let chunk = stream
                .next()
                .await
                .ok_or_else(|| anyhow::anyhow!("log stream ended"))??;
            seen.push_str(&String::from_utf8_lossy(&chunk));
        }
        Ok::<(), anyhow::Error>(())
    })
    .await
    .map_err(|_| anyhow::anyhow!("timed out waiting for {needle}"))??;
    Ok(())
}

fn append(path: &std::path::Path, text: &str) -> Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new().append(true).open(path)?;
    file.write_all(text.as_bytes())?;
    Ok(())
}

#[tokio::test]
async fn log_stream_handles_partial_lines_and_truncation() -> Result<()> {
    let env = TestEnv::new()?;
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    let path = logs.join("web_app.log");
    std::fs::write(&path, "2026-01-01T00:00:00Z INFO first-line\n")?;

    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let response = app
        .oneshot(request(
            "GET",
            "/api/logs/stream?stack=web_app&level=INFO&token=test-token",
            None,
            None,
        )?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let mut stream = response.into_body().into_data_stream();
    let mut seen = String::new();
    read_until(&mut stream, &mut seen, "first-line").await?;

    append(&path, "2026-01-01T00:00:01Z INFO second-line")?;
    let quiet = tokio::time::timeout(Duration::from_secs(2), stream.next()).await;
    assert!(quiet.is_err(), "partial line must stay unread");

    append(&path, "\n")?;
    read_until(&mut stream, &mut seen, "second-line").await?;

    std::fs::write(&path, "2026-01-01T00:00:02Z INFO third-line\n")?;
    read_until(&mut stream, &mut seen, "third-line").await?;
    Ok(())
}
