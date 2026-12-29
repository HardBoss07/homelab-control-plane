//! Fail-closed behavior of an empty Access allow list.
//!
//! The admin console app is created with no access policy when
//! `access_emails` is empty, so Cloudflare denies every request. The admin
//! webhook app stays a bypass so external senders keep reaching it.

use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use axum::Router;
use axum::extract::State;
use axum::response::Json;
use axum::routing::any;
use hl_ingress::{AccessPolicy, CloudflareClient, IngressProvider};
use serde_json::{Value, json};

/// Shared state handed to the fail-closed stub endpoint.
#[derive(Clone)]
struct FailClosedState {
    calls: Arc<Mutex<Vec<String>>>,
    bodies: Arc<Mutex<Vec<Value>>>,
}

/// Records every request as `METHOD path` and captures every POST body.
/// Answers the Cloudflare Access endpoints the client polls during an app
/// upsert and policy replacement.
async fn fail_closed_endpoint(
    State(state): State<FailClosedState>,
    request: axum::extract::Request,
) -> Json<Value> {
    let path = request.uri().path().to_owned();
    let method = request.method().clone();
    if let Ok(mut log) = state.calls.lock() {
        log.push(format!("{method} {path}"));
    }
    if method == axum::http::Method::POST {
        let bytes = axum::body::to_bytes(request.into_body(), usize::MAX)
            .await
            .expect("read request body");
        let body: Value = serde_json::from_slice(&bytes).expect("parse request body");
        if let Ok(mut log) = state.bodies.lock() {
            log.push(body);
        }
    }
    if method == axum::http::Method::GET && path.ends_with("/access/apps") {
        return Json(json!({ "success": true, "result": [] }));
    }
    if method == axum::http::Method::GET && path.ends_with("/policies") {
        return Json(json!({ "success": true, "result": [{ "id": "policy-old" }] }));
    }
    Json(json!({ "success": true, "result": { "id": "app-1" } }))
}

#[tokio::test]
async fn empty_allow_policy_clears_policies_and_never_posts_a_body() -> Result<()> {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let state = FailClosedState {
        calls: Arc::clone(&calls),
        bodies: Arc::clone(&bodies),
    };
    let app = Router::new()
        .fallback(any(fail_closed_endpoint))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = CloudflareClient::new("token", "account", "zone")?
        .with_base_url(format!("http://{address}"));

    // The admin console app with no configured identities must fail closed.
    let policy = AccessPolicy {
        name: "homelab-admin-console".into(),
        domain: "control.example.com".into(),
        decision: "allow".into(),
        allowed_emails: Vec::new(),
    };
    client.put_access_policy(&policy).await?;

    let calls = calls.lock().expect("lock calls");
    // The app is created or updated, and the stale policy is cleared.
    assert!(
        calls
            .iter()
            .any(|call| call == "GET /accounts/account/access/apps"),
        "the app lookup must run: {calls:?}"
    );
    assert!(
        calls
            .iter()
            .any(|call| call == "DELETE /accounts/account/access/apps/app-1/policies/policy-old"),
        "the stale policy must be cleared: {calls:?}"
    );
    // No policy body may be posted: an empty allow list must never widen to
    // an Allow-Everyone rule.
    assert!(
        !calls
            .iter()
            .any(|call| call.starts_with("POST") && call.ends_with("/policies")),
        "a closed policy must not post a policy body: {calls:?}"
    );
    drop(calls);

    // Only the app creation body was posted; it carries no include rules.
    let bodies = bodies.lock().expect("lock bodies");
    assert!(!bodies.is_empty(), "the app upsert body was posted");
    assert!(
        bodies.iter().all(|body| body.get("include").is_none()),
        "no policy body may carry include rules: {bodies:?}"
    );
    drop(bodies);
    server.abort();
    Ok(())
}

#[tokio::test]
async fn empty_bypass_policy_still_grants_everyone() -> Result<()> {
    // The admin webhook app is a bypass with no identities: external senders
    // must reach it without an Access prompt.
    let calls = Arc::new(Mutex::new(Vec::new()));
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let state = FailClosedState {
        calls: Arc::clone(&calls),
        bodies: Arc::clone(&bodies),
    };
    let app = Router::new()
        .fallback(any(fail_closed_endpoint))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = CloudflareClient::new("token", "account", "zone")?
        .with_base_url(format!("http://{address}"));

    let policy = AccessPolicy {
        name: "homelab-admin-webhooks".into(),
        domain: "control.example.com/webhooks/*".into(),
        decision: "bypass".into(),
        allowed_emails: Vec::new(),
    };
    client.put_access_policy(&policy).await?;

    let bodies = bodies.lock().expect("lock bodies");
    let posted = bodies
        .iter()
        .find(|body| body.get("include").is_some())
        .cloned();
    let posted = posted.context("a bypass policy must post its body")?;
    assert_eq!(posted["include"], json!([{ "everyone": {} }]));
    drop(bodies);
    server.abort();
    Ok(())
}
