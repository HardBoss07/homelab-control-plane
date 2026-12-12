use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::Result;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use homelab_d::DaemonContext;
use homelab_tests::TestEnv;
use tower::ServiceExt;

use crate::common::{RecordingDeployer, signature, test_manifest};

const PUSH: &[u8] = br#"{"repository":{"full_name":"owner/web-app"},"ref":"refs/heads/main"}"#;
const PACKAGE: &[u8] = br#"{"repository":{"full_name":"owner/web-app"},"action":"published"}"#;
const REGISTRY: &[u8] =
    br#"{"events":[{"action":"push","target":{"repository":"owner/web-app"}}]}"#;

fn context(env: &TestEnv) -> Result<Arc<DaemonContext>> {
    Ok(Arc::new(
        DaemonContext::new(
            env.layout().clone(),
            test_manifest(true),
            Arc::new(RecordingDeployer::default()),
        )?
        .with_webhook_secret("super-secret"),
    ))
}

fn raw_signature(secret: &str, body: &[u8]) -> Result<String> {
    let prefixed = signature(secret, body)?;
    Ok(prefixed
        .strip_prefix("sha256=")
        .unwrap_or(&prefixed)
        .to_owned())
}

#[tokio::test]
async fn forgejo_accepts_unprefixed_signature_and_rejects_replays() -> Result<()> {
    let env = TestEnv::new()?;
    let context = context(&env)?;
    let app = homelab_d::webhook::router(context.clone());

    let request = |delivery: &str| -> Result<Request<Body>> {
        Ok(Request::builder()
            .method("POST")
            .uri("/webhooks/forgejo")
            .header("x-forgejo-delivery", delivery)
            .header("x-forgejo-event", "push")
            .header("x-forgejo-signature", raw_signature("super-secret", PUSH)?)
            .body(Body::from(PUSH.to_vec()))?)
    };

    assert_eq!(
        app.clone().oneshot(request("forgejo-1")?).await?.status(),
        StatusCode::OK
    );
    assert_eq!(
        app.clone().oneshot(request("forgejo-1")?).await?.status(),
        StatusCode::CONFLICT
    );

    let forged = Request::builder()
        .method("POST")
        .uri("/webhooks/forgejo")
        .header("x-forgejo-delivery", "forgejo-2")
        .header("x-forgejo-signature", "not-hex")
        .body(Body::from(PUSH.to_vec()))?;
    assert_eq!(
        app.oneshot(forged).await?.status(),
        StatusCode::UNAUTHORIZED
    );
    Ok(())
}

#[tokio::test]
async fn registry_and_generic_routes_deploy_matching_stacks() -> Result<()> {
    let env = TestEnv::new()?;
    let deployer = Arc::new(RecordingDeployer::default());
    let context = Arc::new(
        DaemonContext::new(env.layout().clone(), test_manifest(true), deployer.clone())?
            .with_webhook_secret("super-secret"),
    );
    let app = homelab_d::webhook::router(context);

    let registry = Request::builder()
        .method("POST")
        .uri("/webhooks/registry")
        .header("x-registry-delivery", "registry-1")
        .header("x-registry-signature", signature("super-secret", REGISTRY)?)
        .body(Body::from(REGISTRY.to_vec()))?;
    assert_eq!(
        app.clone().oneshot(registry).await?.status(),
        StatusCode::OK
    );

    let generic = Request::builder()
        .method("POST")
        .uri("/webhooks/generic")
        .header("x-webhook-delivery", "generic-1")
        .header("x-webhook-event", "package")
        .header("x-webhook-signature", signature("super-secret", PACKAGE)?)
        .body(Body::from(PACKAGE.to_vec()))?;
    assert_eq!(app.clone().oneshot(generic).await?.status(), StatusCode::OK);

    assert_eq!(deployer.calls.load(Ordering::SeqCst), 2);

    let unknown = Request::builder()
        .method("POST")
        .uri("/webhooks/bitbucket")
        .body(Body::from(PUSH.to_vec()))?;
    assert_eq!(app.oneshot(unknown).await?.status(), StatusCode::NOT_FOUND);
    Ok(())
}
