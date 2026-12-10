use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::Result;
use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use homelab_d::{AuditLogger, DaemonContext, DaemonState};
use homelab_tests::TestEnv;
use tower::ServiceExt;

use crate::common::{RecordingDeployer, signature, test_manifest};

fn push_request(body: &[u8], event: Option<&str>, secret: &str) -> Result<Request<Body>> {
    let mut builder = Request::builder()
        .method("POST")
        .uri("/webhooks/github")
        .header("x-hub-signature-256", signature(secret, body)?);
    if let Some(event) = event {
        builder = builder.header("x-github-event", event);
    }
    Ok(builder.body(Body::from(body.to_vec()))?)
}

#[tokio::test]
async fn webhook_verifies_hmac_and_deploys_matching_stack() -> Result<()> {
    let env = TestEnv::new()?;
    let deployer = Arc::new(RecordingDeployer::default());
    let context = Arc::new(
        DaemonContext::new(env.layout().clone(), test_manifest(true), deployer.clone())?
            .with_webhook_secret("super-secret"),
    );
    let app = homelab_d::webhook::router(context.clone());
    let body = br#"{"repository":{"full_name":"owner/web-app"},"ref":"refs/heads/main"}"#;

    let missing = Request::builder()
        .method("POST")
        .uri("/webhooks/github")
        .body(Body::from(body.to_vec()))?;
    assert_eq!(
        app.clone().oneshot(missing).await?.status(),
        StatusCode::UNAUTHORIZED
    );

    let tampered = Request::builder()
        .method("POST")
        .uri("/webhooks/github")
        .header("x-hub-signature-256", signature("super-secret", b"other")?)
        .body(Body::from(body.to_vec()))?;
    assert_eq!(
        app.clone().oneshot(tampered).await?.status(),
        StatusCode::UNAUTHORIZED
    );

    let valid = push_request(body, None, "super-secret")?;
    let response = app.oneshot(valid).await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(deployer.calls.load(Ordering::SeqCst), 1);

    let state = DaemonState::load(env.layout())?;
    assert_eq!(
        state.current("web_app").map(|r| r.digest.as_str()),
        Some("digest-web_app")
    );
    assert_eq!(AuditLogger::for_layout(env.layout()).read_all()?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn webhook_ignores_non_matching_branch_and_deleted_refs() -> Result<()> {
    let env = TestEnv::new()?;
    let deployer = Arc::new(RecordingDeployer::default());
    let context = Arc::new(
        DaemonContext::new(env.layout().clone(), test_manifest(true), deployer.clone())?
            .with_webhook_secret("super-secret"),
    );
    let app = homelab_d::webhook::router(context);

    let dev = br#"{"repository":{"full_name":"owner/web-app"},"ref":"refs/heads/dev"}"#;
    let response = app
        .clone()
        .oneshot(push_request(dev, None, "super-secret")?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(deployer.calls.load(Ordering::SeqCst), 0);

    let tag = br#"{"repository":{"full_name":"owner/web-app"},"ref":"refs/tags/v1.0.0"}"#;
    let response = app
        .clone()
        .oneshot(push_request(tag, None, "super-secret")?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(deployer.calls.load(Ordering::SeqCst), 0);

    let deleted =
        br#"{"repository":{"full_name":"owner/web-app"},"ref":"refs/heads/main","deleted":true}"#;
    let response = app
        .oneshot(push_request(deleted, None, "super-secret")?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(deployer.calls.load(Ordering::SeqCst), 0);
    Ok(())
}

#[tokio::test]
async fn webhook_filters_non_push_events_and_missing_refs() -> Result<()> {
    let env = TestEnv::new()?;
    let deployer = Arc::new(RecordingDeployer::default());
    let context = Arc::new(
        DaemonContext::new(env.layout().clone(), test_manifest(true), deployer.clone())?
            .with_webhook_secret("super-secret"),
    );
    let app = homelab_d::webhook::router(context);

    let pull_request =
        br#"{"action":"opened","repository":{"full_name":"owner/web-app"},"ref":"refs/heads/main"}"#;
    let response = app
        .clone()
        .oneshot(push_request(
            pull_request,
            Some("pull_request"),
            "super-secret",
        )?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(deployer.calls.load(Ordering::SeqCst), 0);

    let issues = br#"{"action":"opened","repository":{"full_name":"owner/web-app"}}"#;
    let response = app
        .clone()
        .oneshot(push_request(issues, Some("issues"), "super-secret")?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(deployer.calls.load(Ordering::SeqCst), 0);

    let missing_ref = br#"{"repository":{"full_name":"owner/web-app"}}"#;
    let response = app
        .clone()
        .oneshot(push_request(missing_ref, Some("push"), "super-secret")?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(deployer.calls.load(Ordering::SeqCst), 0);

    let package = br#"{"action":"published","repository":{"full_name":"owner/web-app"}}"#;
    let response = app
        .oneshot(push_request(package, Some("package"), "super-secret")?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(deployer.calls.load(Ordering::SeqCst), 1);
    Ok(())
}

#[tokio::test]
async fn webhook_picks_up_manifest_changes_on_disk() -> Result<()> {
    let env = TestEnv::new()?;
    let deployer = Arc::new(RecordingDeployer::default());
    let context = Arc::new(
        DaemonContext::new(env.layout().clone(), test_manifest(false), deployer.clone())?
            .with_webhook_secret("super-secret"),
    );
    let app = homelab_d::webhook::router(context);

    let updated = test_manifest(true).to_toml_string()?;
    std::fs::write(env.layout().manifest_path(), updated)?;

    let body = br#"{"repository":{"full_name":"owner/web-app"},"ref":"refs/heads/main"}"#;
    let response = app
        .oneshot(push_request(body, Some("push"), "super-secret")?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(deployer.calls.load(Ordering::SeqCst), 1);
    Ok(())
}

#[tokio::test]
async fn webhook_ping_returns_pong_without_deploying() -> Result<()> {
    let env = TestEnv::new()?;
    let deployer = Arc::new(RecordingDeployer::default());
    let context = Arc::new(
        DaemonContext::new(env.layout().clone(), test_manifest(true), deployer.clone())?
            .with_webhook_secret("super-secret"),
    );
    let app = homelab_d::webhook::router(context);

    let body = br#"{"zen":"Keep it simple."}"#;
    let response = app
        .oneshot(push_request(body, Some("ping"), "super-secret")?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);

    let bytes = to_bytes(response.into_body(), usize::MAX).await?;
    let payload: serde_json::Value = serde_json::from_slice(&bytes)?;
    assert_eq!(payload["pong"], serde_json::Value::Bool(true));
    assert_eq!(deployer.calls.load(Ordering::SeqCst), 0);
    Ok(())
}
