//! Shared mock Cloudflare server helpers for Configuration Rule tests.

use std::sync::{Arc, Mutex};

use anyhow::Result;
use axum::Router;
use axum::extract::State;
use axum::http::{Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use hl_ingress::CloudflareClient;
use serde_json::{Value, json};

pub struct MockState {
    pub security_level: String,
    pub security_forbidden: bool,
    pub ruleset: Option<Value>,
    pub ruleset_forbidden: bool,
    pub writes_forbidden: bool,
    pub calls: Mutex<Vec<String>>,
    pub bodies: Mutex<Vec<Value>>,
}

impl MockState {
    pub fn new(security_level: &str) -> Self {
        Self {
            security_level: security_level.to_owned(),
            security_forbidden: false,
            ruleset: None,
            ruleset_forbidden: false,
            writes_forbidden: false,
            calls: Mutex::new(Vec::new()),
            bodies: Mutex::new(Vec::new()),
        }
    }
}

fn ok(result: Value) -> Response {
    (
        StatusCode::OK,
        axum::Json(json!({ "success": true, "result": result })),
    )
        .into_response()
}

fn forbidden() -> Response {
    (
        StatusCode::FORBIDDEN,
        axum::Json(json!({
            "success": false,
            "errors": [{ "message": "Authentication error" }]
        })),
    )
        .into_response()
}

async fn mock_cloudflare(
    State(state): State<Arc<MockState>>,
    request: axum::extract::Request,
) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    if let Ok(mut calls) = state.calls.lock() {
        calls.push(format!("{} {path}", method.as_str()));
    }
    if path.ends_with("/settings/security_level") {
        if state.security_forbidden {
            return forbidden();
        }
        return ok(json!({ "value": state.security_level }));
    }
    if path.ends_with("/rulesets/phases/http_config_settings/entrypoint") {
        if state.ruleset_forbidden {
            return forbidden();
        }
        return match &state.ruleset {
            Some(ruleset) => ok(ruleset.clone()),
            None => (
                StatusCode::NOT_FOUND,
                axum::Json(json!({
                    "success": false,
                    "errors": [{ "message": "could not find entrypoint ruleset" }]
                })),
            )
                .into_response(),
        };
    }
    if (method == Method::POST || method == Method::PATCH) && path.contains("/rulesets") {
        if state.writes_forbidden {
            return forbidden();
        }
        let bytes = match axum::body::to_bytes(request.into_body(), usize::MAX).await {
            Ok(bytes) => bytes,
            Err(error) => return (StatusCode::BAD_REQUEST, error.to_string()).into_response(),
        };
        let body: Value = match serde_json::from_slice(&bytes) {
            Ok(body) => body,
            Err(error) => return (StatusCode::BAD_REQUEST, error.to_string()).into_response(),
        };
        if method == Method::POST && path.ends_with("/rulesets") {
            let has_name = body
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|name| !name.trim().is_empty());
            if !has_name {
                return (
                    StatusCode::BAD_REQUEST,
                    axum::Json(json!({
                        "success": false,
                        "errors": [{ "message": "name is required" }]
                    })),
                )
                    .into_response();
            }
        }
        if let Ok(mut bodies) = state.bodies.lock() {
            bodies.push(body);
        }
        return ok(json!({ "id": "rule-1" }));
    }
    ok(json!({}))
}

pub async fn spawn(
    state: Arc<MockState>,
) -> Result<(CloudflareClient, tokio::task::JoinHandle<()>)> {
    let app = Router::new()
        .fallback(any(mock_cloudflare))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = CloudflareClient::new("token", "account", "zone")?
        .with_base_url(format!("http://{address}"));
    Ok((client, server))
}

pub fn calls(state: &MockState) -> Result<Vec<String>> {
    Ok(state
        .calls
        .lock()
        .map_err(|error| anyhow::anyhow!("{error}"))?
        .clone())
}

pub fn bodies(state: &MockState) -> Result<Vec<Value>> {
    Ok(state
        .bodies
        .lock()
        .map_err(|error| anyhow::anyhow!("{error}"))?
        .clone())
}
