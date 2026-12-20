use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::Result;
use axum::http::StatusCode;
use homelab_d::{AuditLogger, DaemonContext};
use homelab_tests::TestEnv;
use tower::ServiceExt;

use super::common::{RecordingDeployer, test_manifest};
use super::webhook::{push_request, push_request_with_id};

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn webhook_verifies_ephemeral_vault_on_one_worker() -> Result<()> {
    let env = TestEnv::new()?;
    let identity = hl_secrets::VaultIdentity::generate();
    std::fs::write(
        env.layout().secrets_dir().join("identity.key"),
        identity.secret_key().as_bytes(),
    )?;
    let mut vault = hl_secrets::VaultData::new();
    vault.set_admin(hl_core::GITHUB_WEBHOOK_SECRET_KEY, "vault-secret");
    hl_secrets::save_vault(env.layout(), &identity, &vault)?;

    let deployer = Arc::new(RecordingDeployer::default());
    let context = Arc::new(
        DaemonContext::new(env.layout().clone(), test_manifest(true), deployer.clone())?
            .use_ephemeral_secrets(),
    );
    let app = homelab_d::webhook::router(context);
    let body = br#"{"repository":{"full_name":"owner/web-app"},"ref":"refs/heads/main"}"#;

    let invalid = push_request(body, None, "wrong-secret")?;
    assert_eq!(
        app.clone().oneshot(invalid).await?.status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(deployer.calls.load(Ordering::SeqCst), 0);

    let valid = push_request_with_id(body, Some("push"), "vault-secret", "delivery-ephemeral")?;
    assert_eq!(app.clone().oneshot(valid).await?.status(), StatusCode::OK);
    assert_eq!(deployer.calls.load(Ordering::SeqCst), 1);

    let replay = push_request_with_id(body, Some("push"), "vault-secret", "delivery-ephemeral")?;
    assert_eq!(app.oneshot(replay).await?.status(), StatusCode::CONFLICT);
    assert_eq!(deployer.calls.load(Ordering::SeqCst), 1);
    assert_eq!(AuditLogger::for_layout(env.layout()).read_all()?.len(), 1);
    Ok(())
}
