use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use async_trait::async_trait;
use axum::Router;
use axum::body::Body;
use axum::extract::connect_info::ConnectInfo;
use axum::http::{HeaderMap, Request, StatusCode};
use hl_core::{
    BuildMode, Exposure, IngressConfig, Manifest, NodeConfig, PathLayout, RouteConfig, SourceType,
    StackConfig,
};
use homelab_d::{DaemonContext, DaemonResult, DeployOutcome, StackDeployer, WebState};
use homelab_tests::TestEnv;
use serde_json::Value;
use tower::ServiceExt;

#[derive(Debug, Default)]
pub struct ImageDeployer {
    pub images: Mutex<Vec<String>>,
    pub stops: Mutex<Vec<String>>,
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

    async fn stop(
        &self,
        _layout: &PathLayout,
        stack_name: &str,
        _stack: &StackConfig,
    ) -> DaemonResult<()> {
        if let Ok(mut stops) = self.stops.lock() {
            stops.push(stack_name.to_owned());
        }
        Ok(())
    }
}

pub fn manifest() -> Manifest {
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
            bypass_under_attack: false,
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
            update: Default::default(),
        },
    );
    Manifest {
        node: NodeConfig {
            name: "node".to_owned(),
            domain: "example.com".to_owned(),
            tailscale_ip: "100.64.0.1".to_owned(),
            proxy_network: "proxy-net".to_owned(),
            proxy_cidr: None,
        },
        ingress: IngressConfig {
            provider: "cloudflare".to_owned(),
            cf_api_token_key: "CF_API_TOKEN".to_owned(),
            cf_account_id_key: "CF_ACCOUNT_ID".to_owned(),
            cf_zone_id_key: "CF_ZONE_ID".to_owned(),
            cf_tunnel_id_key: "CF_TUNNEL_ID".to_owned(),
            admin_subdomain: "control".into(),
            reconcile_interval_secs: 3_600,
            access_emails: Vec::new(),
        },
        backup: None,
        stacks,
    }
}

/// Builds the console state every test app shares, with the fixed test
/// bearer token.
pub fn web_state(context: DaemonContext) -> Arc<WebState> {
    Arc::new(WebState::with_token(Arc::new(context), "test-token"))
}

pub fn app(context: DaemonContext) -> Router {
    homelab_d::web_router(web_state(context))
}

pub fn request(
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
) -> Result<Request<Body>> {
    // The default peer is loopback so `/healthz` behaves like the local probe.
    request_from(
        method,
        uri,
        token,
        body,
        std::net::SocketAddr::from(([127, 0, 0, 1], 40000)),
    )
}

pub fn request_from(
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Option<Value>,
    peer: std::net::SocketAddr,
) -> Result<Request<Body>> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .extension(ConnectInfo(peer));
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

/// Builds a request carrying arbitrary extra headers, such as a session
/// cookie or `X-Forwarded-Proto`, with no bearer token and no body.
pub fn request_with_headers(
    method: &str,
    uri: &str,
    headers: &[(&str, String)],
) -> Result<Request<Body>> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .extension(ConnectInfo(std::net::SocketAddr::from((
            [127, 0, 0, 1],
            40000,
        ))));
    for (name, value) in headers {
        builder = builder.header(*name, value.clone());
    }
    Ok(builder.body(Body::empty())?)
}

pub async fn call(app: &Router, request: Request<Body>) -> Result<(StatusCode, Value)> {
    let response = app.clone().oneshot(request).await?;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Ok((status, value))
}

/// Calls the app and returns the status, JSON body, and response headers.
pub async fn call_headers(
    app: &Router,
    request: Request<Body>,
) -> Result<(StatusCode, Value, HeaderMap)> {
    let response = app.clone().oneshot(request).await?;
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Ok((status, value, headers))
}

/// Extracts the `Set-Cookie` value from a response, or an empty string.
pub fn set_cookie(headers: &HeaderMap) -> String {
    headers
        .get("set-cookie")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
        .unwrap_or_default()
}

/// Extracts the opaque token from a `hl-session` `Set-Cookie` value.
pub fn session_token(cookie: &str) -> String {
    cookie
        .split('=')
        .nth(1)
        .and_then(|rest| rest.split(';').next())
        .unwrap_or("")
        .trim()
        .to_owned()
}

/// Builds a `Cookie` request header for the given session token.
pub fn cookie_header(token: &str) -> String {
    format!("hl-session={token}")
}

pub fn context(env: &TestEnv, deployer: Arc<ImageDeployer>) -> Result<DaemonContext> {
    Ok(DaemonContext::new(
        env.layout().clone(),
        manifest(),
        deployer,
    )?)
}
