//! WEB-15: async web apply queue, 202 contract, conflicts, and no-start parity.

use std::sync::Arc;

use anyhow::{Context, Result};
use async_trait::async_trait;
use axum::http::StatusCode;
use hl_core::{PathLayout, StackConfig};
use homelab_d::{DaemonContext, DaemonResult, DeployOutcome, StackDeployer};
use homelab_tests::TestEnv;
use serde_json::{Value, json};
use tokio::sync::Notify;
use tower::ServiceExt;

use super::common::{ImageDeployer, app, call, manifest, request};

async fn queue_apply(app: &axum::Router, body: Value) -> Result<(StatusCode, Value)> {
    call(
        app,
        request("POST", "/api/apply", Some("test-token"), Some(body))?,
    )
    .await
}

async fn stream_job_events(app: &axum::Router, response: &Value) -> Result<(StatusCode, String)> {
    let events_url = response["events_url"]
        .as_str()
        .context("events_url missing from apply response")?;
    let events_request = request("GET", events_url, Some("test-token"), None)?;
    let response = app.clone().oneshot(events_request).await?;
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
    Ok((status, String::from_utf8_lossy(&bytes).into_owned()))
}

#[tokio::test]
async fn web_apply_warns_missing_secrets_and_finalizes_ingress() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut config = manifest();
    let stack = config
        .stacks
        .get_mut("web_app")
        .context("web_app stack missing from fixture")?;
    stack.secrets = vec!["API_KEY".to_owned()];
    let deployer = Arc::new(ImageDeployer::default());
    let context = DaemonContext::new(layout.clone(), config, deployer.clone())?;
    let app = app(context);

    let (status, accepted) = queue_apply(&app, json!({ "stack": "web_app" })).await?;
    assert_eq!(status, StatusCode::ACCEPTED, "apply response: {accepted}");
    let job_id = accepted["job_id"]
        .as_str()
        .context("job_id missing from 202 response")?;
    assert!(!job_id.is_empty());
    assert_eq!(accepted["status"], "queued");
    assert_eq!(
        accepted["events_url"],
        format!("/api/apply/jobs/{job_id}/events")
    );
    assert_eq!(accepted.as_object().map(|object| object.len()), Some(3));

    let (events_status, events) = stream_job_events(&app, &accepted).await?;
    assert_eq!(events_status, StatusCode::OK);
    assert!(
        events.contains("stack 'web_app' is missing 1 vault secret key(s)"),
        "missing secret warning absent from events: {events}"
    );
    assert!(events.contains("\"ingress_finalized\":true"));
    assert!(events.contains("\"no_start\":false"));
    assert!(events.contains("\"health\":{"));

    let drift = hl_ingress::check_local_drift(layout, &manifest())?;
    assert!(
        matches!(drift, hl_ingress::DriftStatus::InSync { .. }),
        "apply must finalize ingress to match the manifest"
    );
    let images = deployer
        .images
        .lock()
        .map_err(|_| anyhow::anyhow!("deployer image lock poisoned"))?;
    assert_eq!(images.len(), 1, "normal apply must deploy the stack once");
    Ok(())
}

#[tokio::test]
async fn web_apply_no_start_renders_without_starting_containers() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let deployer = Arc::new(ImageDeployer::default());
    let context = DaemonContext::new(layout.clone(), manifest(), deployer.clone())?;
    let app = app(context);

    let (status, accepted) =
        queue_apply(&app, json!({ "stack": "web_app", "no_start": true })).await?;
    assert_eq!(status, StatusCode::ACCEPTED, "apply response: {accepted}");
    let (events_status, events) = stream_job_events(&app, &accepted).await?;
    assert_eq!(events_status, StatusCode::OK);
    assert!(events.contains("\"rendered\":[\"web_app\"]"));
    assert!(events.contains("\"no_start\":true"));
    assert!(hl_docker::standalone_file_path(layout, "web_app").is_file());
    assert!(layout.traefik_dynamic_path().is_file());
    assert!(
        !layout.stack_env_dir("web_app").exists(),
        "no_start render must remove the scoped env file"
    );
    let images = deployer
        .images
        .lock()
        .map_err(|_| anyhow::anyhow!("deployer image lock poisoned"))?;
    assert!(
        images.is_empty(),
        "no_start must not deploy or start containers"
    );
    Ok(())
}

#[derive(Debug, Default)]
struct BlockingDeployer {
    started: Notify,
    release: Notify,
}

#[async_trait]
impl StackDeployer for BlockingDeployer {
    async fn deploy(
        &self,
        _layout: &PathLayout,
        _stack_name: &str,
        stack: &StackConfig,
    ) -> DaemonResult<DeployOutcome> {
        self.started.notify_one();
        self.release.notified().await;
        Ok(DeployOutcome {
            image: stack.image.clone().unwrap_or_default(),
            digest: "sha256:next".to_owned(),
        })
    }

    async fn stop(
        &self,
        _layout: &PathLayout,
        _stack_name: &str,
        _stack: &StackConfig,
    ) -> DaemonResult<()> {
        Ok(())
    }
}

#[tokio::test]
async fn web_apply_rejects_overlapping_run_with_active_job_id() -> Result<()> {
    let env = TestEnv::new()?;
    let deployer = Arc::new(BlockingDeployer::default());
    let context = DaemonContext::new(env.layout().clone(), manifest(), deployer.clone())?;
    let app = app(context);

    let (status, first) = queue_apply(&app, json!({ "stack": "web_app" })).await?;
    assert_eq!(status, StatusCode::ACCEPTED, "first apply: {first}");
    let first_id = first["job_id"]
        .as_str()
        .context("first job_id missing")?
        .to_owned();
    deployer.started.notified().await;

    let (status, conflict) = queue_apply(&app, json!({ "stack": "web_app" })).await?;
    assert_eq!(status, StatusCode::CONFLICT, "second apply: {conflict}");
    assert_eq!(conflict["code"], "apply_in_progress");
    assert_eq!(conflict["active_job_id"], first_id);
    assert_eq!(conflict["active_status"], "running");

    deployer.release.notify_waiters();
    let (events_status, events) = stream_job_events(&app, &first).await?;
    assert_eq!(events_status, StatusCode::OK);
    assert!(
        events.contains("\"status\":\"completed\""),
        "events: {events}"
    );
    Ok(())
}
