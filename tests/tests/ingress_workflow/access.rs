//! Access application revocation when identities or routes are removed.

use std::sync::{Arc, Mutex};

use anyhow::Result;
use axum::Router;
use axum::extract::State;
use axum::response::Json;
use axum::routing::any;
use hl_ingress::{
    AccessApplication, AccessPolicy, CloudflareClient, IngressProvider, plan_ingress, reconcile,
};
use serde_json::{Value, json};

use super::common::{MockProvider, make_manifest};

async fn policies_endpoint(
    State(bodies): State<Arc<Mutex<Vec<Value>>>>,
    request: axum::extract::Request,
) -> Json<Value> {
    let path = request.uri().path().to_owned();
    let method = request.method().clone();
    if method == axum::http::Method::GET && path.ends_with("/access/apps") {
        return Json(json!({ "success": true, "result": [] }));
    }
    if method == axum::http::Method::POST && path.ends_with("/access/apps") {
        return Json(json!({ "success": true, "result": { "id": "app-1" } }));
    }
    if method == axum::http::Method::POST {
        let bytes = axum::body::to_bytes(request.into_body(), usize::MAX)
            .await
            .expect("read access policy body");
        let body: Value = serde_json::from_slice(&bytes).expect("parse access policy body");
        bodies.lock().expect("lock captured bodies").push(body);
        return Json(json!({ "success": true, "result": {} }));
    }
    Json(json!({ "success": true, "result": [] }))
}

#[tokio::test]
async fn bypass_uses_everyone_while_allow_uses_configured_identities() -> Result<()> {
    let bodies = Arc::new(Mutex::new(Vec::new()));
    let app = Router::new()
        .fallback(any(policies_endpoint))
        .with_state(Arc::clone(&bodies));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = CloudflareClient::new("token", "account", "zone")?
        .with_base_url(format!("http://{address}"));

    let mut policy = AccessPolicy {
        name: "homelab-bypass".into(),
        domain: "public.example.com".into(),
        decision: "bypass".into(),
        allowed_emails: vec!["alice@example.com".into()],
    };
    client.put_access_policy(&policy).await?;

    policy.decision = "allow".into();
    client.put_access_policy(&policy).await?;

    let bodies = bodies.lock().expect("lock captured bodies");
    assert_eq!(bodies.len(), 2);
    assert_eq!(bodies[0]["include"], json!([{ "everyone": {} }]));
    assert_eq!(
        bodies[1]["include"],
        json!([{ "email": { "email": "alice@example.com" } }])
    );
    drop(bodies);
    server.abort();
    Ok(())
}

#[tokio::test]
async fn revokes_stale_access_apps_and_narrows_identities() -> Result<()> {
    let mut manifest = make_manifest();
    manifest.ingress.access_emails = vec!["alice@example.com".into()];
    let desired = plan_ingress(&manifest, "tunnel-123");
    let live_name = desired.access[0].name.clone();
    let provider = MockProvider {
        existing: desired.dns.clone(),
        live: Some(desired.tunnel.clone()),
        apps: vec![
            AccessApplication {
                id: "live-app".into(),
                name: live_name.clone(),
                domain: "admin.example.com".into(),
            },
            AccessApplication {
                id: "stale-app".into(),
                name: "homelab-old_app-0-old.example.com".into(),
                domain: "old.example.com".into(),
            },
            AccessApplication {
                id: "duplicate-app".into(),
                name: live_name.clone(),
                domain: "old-admin.example.com".into(),
            },
            AccessApplication {
                id: "dashboard-app".into(),
                name: "manual-dashboard-app".into(),
                domain: "manual.example.com".into(),
            },
        ],
        policies: Mutex::new(Vec::new()),
        calls: Mutex::new(Vec::new()),
    };

    reconcile(&provider, &manifest, "tunnel-123").await?;
    let calls = provider.calls();
    assert!(calls.iter().any(|call| call == "delete-access:stale-app"));
    assert!(
        calls
            .iter()
            .any(|call| call == "delete-access:duplicate-app"),
        "an obsolete-domain duplicate with a desired name must be deleted: {calls:?}"
    );
    assert!(!calls.iter().any(|call| call == "delete-access:live-app"));
    assert!(
        !calls
            .iter()
            .any(|call| call == "delete-access:dashboard-app"),
        "apps without the managed prefix must be left alone: {calls:?}"
    );

    let policies = provider
        .policies
        .lock()
        .map(|policies| policies.clone())
        .unwrap_or_default();
    assert_eq!(policies.len(), 3);
    assert_eq!(policies[0].allowed_emails, vec!["alice@example.com"]);
    Ok(())
}

#[derive(Clone)]
struct MigrationState {
    calls: Arc<Mutex<Vec<String>>>,
}

async fn migration_endpoint(
    State(state): State<MigrationState>,
    request: axum::extract::Request,
) -> Json<Value> {
    let path = request.uri().path().to_owned();
    let method = request.method().clone();
    state
        .calls
        .lock()
        .expect("lock migration calls")
        .push(format!("{method} {path}"));
    if method == axum::http::Method::GET && path.ends_with("/access/apps") {
        return Json(json!({
            "success": true,
            "result": [{
                "id": "app-webhooks",
                "name": "homelab-admin-webhooks",
                "domain": "control.m4tt3o.dev/webhooks"
            }]
        }));
    }
    if method == axum::http::Method::PUT && path.ends_with("/access/apps/app-webhooks") {
        return Json(json!({ "success": true, "result": {} }));
    }
    if method == axum::http::Method::GET && path.ends_with("/policies") {
        return Json(json!({ "success": true, "result": [] }));
    }
    Json(json!({ "success": true, "result": {} }))
}

#[tokio::test]
async fn domain_migration_updates_managed_app_in_place_via_put() -> Result<()> {
    let state = MigrationState {
        calls: Arc::new(Mutex::new(Vec::new())),
    };
    let app = Router::new()
        .fallback(any(migration_endpoint))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    let client = CloudflareClient::new("token", "account", "zone")?
        .with_base_url(format!("http://{address}"));
    let policy = AccessPolicy {
        name: "homelab-admin-webhooks".into(),
        domain: "control.m4tt3o.dev/webhooks/*".into(),
        decision: "bypass".into(),
        allowed_emails: Vec::new(),
    };
    client.put_access_policy(&policy).await?;

    let calls = state.calls.lock().expect("lock migration calls");
    assert!(
        calls
            .iter()
            .any(|call| call == "PUT /accounts/account/access/apps/app-webhooks"),
        "the migrated app must be updated in place: {calls:?}"
    );
    assert!(
        !calls
            .iter()
            .any(|call| call == "POST /accounts/account/access/apps"),
        "the migration must not create a second app: {calls:?}"
    );
    drop(calls);
    server.abort();
    Ok(())
}

#[tokio::test]
async fn removing_zero_trust_route_deletes_its_access_app() -> Result<()> {
    let mut manifest = make_manifest();
    manifest.stacks.remove("zero_app");
    let desired = plan_ingress(&manifest, "tunnel-123");
    let provider = MockProvider {
        existing: desired.dns.clone(),
        live: Some(desired.tunnel.clone()),
        apps: vec![AccessApplication {
            id: "removed-app".into(),
            name: "homelab-zero_app-0-admin.example.com".into(),
            domain: "admin.example.com".into(),
        }],
        policies: Mutex::new(Vec::new()),
        calls: Mutex::new(Vec::new()),
    };

    reconcile(&provider, &manifest, "tunnel-123").await?;
    let calls = provider.calls();
    assert!(calls.iter().any(|call| call == "delete-access:removed-app"));
    assert!(
        !calls.iter().any(|call| call == "access:admin.example.com"),
        "the removed route's Access app must not be reapplied"
    );
    Ok(())
}
