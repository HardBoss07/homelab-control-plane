//! F-08b SSE contract for async apply jobs: anti-buffering headers,
//! Last-Event-ID replay, terminal close, and structured 404 for unknown jobs.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::{HeaderMap, StatusCode};
use homelab_d::DaemonContext;
use homelab_tests::TestEnv;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::common::{ImageDeployer, app, call, manifest, request, request_with_headers};

/// Queues one web_app apply and returns the 202 acceptance body.
async fn queue_apply(app: &axum::Router) -> Result<Value> {
    let (status, accepted) = call(
        app,
        request(
            "POST",
            "/api/apply",
            Some("test-token"),
            Some(json!({ "stack": "web_app" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::ACCEPTED, "apply response: {accepted}");
    Ok(accepted)
}

/// Opens the job event stream and reads it to the end, which only happens
/// once the job reaches its terminal event and the stream closes cleanly.
async fn stream_events(
    app: &axum::Router,
    url: &str,
    extra_headers: &[(&str, String)],
) -> Result<(StatusCode, HeaderMap, String)> {
    let mut headers = vec![("authorization", "Bearer test-token".to_owned())];
    headers.extend_from_slice(extra_headers);
    let request = request_with_headers("GET", url, &headers)?;
    let response = app.clone().oneshot(request).await?;
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
    Ok((
        status,
        headers,
        String::from_utf8_lossy(&bytes).into_owned(),
    ))
}

/// Reads the `content-type` header as a string, or returns an empty one.
fn header_str(headers: &HeaderMap, name: &str) -> String {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_owned()
}

#[tokio::test]
async fn web_apply_sse_sets_anti_buffering_headers() -> Result<()> {
    let env = TestEnv::new()?;
    let context = DaemonContext::new(
        env.layout().clone(),
        manifest(),
        Arc::new(ImageDeployer::default()),
    )?;
    let app = app(context);

    let accepted = queue_apply(&app).await?;
    let url = accepted["events_url"]
        .as_str()
        .context("events_url missing from 202 response")?;
    let (status, headers, _body) = stream_events(&app, url, &[]).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        header_str(&headers, "content-type"),
        "text/event-stream; charset=utf-8"
    );
    assert_eq!(
        header_str(&headers, "cache-control"),
        "no-cache, no-transform"
    );
    assert!(
        headers.get("connection").is_none(),
        "HTTP/2 forbids the Connection header on SSE responses"
    );
    assert_eq!(header_str(&headers, "x-accel-buffering"), "no");
    Ok(())
}

#[tokio::test]
async fn web_apply_sse_replays_missed_events_after_last_event_id() -> Result<()> {
    let env = TestEnv::new()?;
    let context = DaemonContext::new(
        env.layout().clone(),
        manifest(),
        Arc::new(ImageDeployer::default()),
    )?;
    let app = app(context);

    let accepted = queue_apply(&app).await?;
    let url = accepted["events_url"]
        .as_str()
        .context("events_url missing from 202 response")?;
    // First pass drains the full stream so the job reaches its terminal event.
    let (_status, _headers, full) = stream_events(&app, url, &[]).await?;
    assert!(
        full.contains("\"status\":\"completed\""),
        "first stream should reach the terminal event: {full}"
    );
    // Second pass replays only buffered events newer than id 1 (queued).
    let (_status, _headers, replay) =
        stream_events(&app, url, &[("last-event-id", "1".to_owned())]).await?;
    assert!(
        !replay.contains("\"status\":\"queued\""),
        "queued event must not replay after Last-Event-ID 1: {replay}"
    );
    assert!(
        replay.contains("event: running"),
        "running event must replay after Last-Event-ID 1: {replay}"
    );
    assert!(
        replay.contains("event: completed"),
        "terminal event must replay after Last-Event-ID 1: {replay}"
    );
    Ok(())
}

#[tokio::test]
async fn web_apply_sse_closes_after_terminal_event() -> Result<()> {
    let env = TestEnv::new()?;
    let context = DaemonContext::new(
        env.layout().clone(),
        manifest(),
        Arc::new(ImageDeployer::default()),
    )?;
    let app = app(context);

    let accepted = queue_apply(&app).await?;
    let url = accepted["events_url"]
        .as_str()
        .context("events_url missing from 202 response")?;
    let (_status, _headers, body) = stream_events(&app, url, &[]).await?;
    let frames: Vec<&str> = body
        .split("\n\n")
        .filter(|frame| !frame.is_empty())
        .collect();
    let last = frames.last().context("no SSE frames in event stream")?;
    assert!(last.contains("event: completed"), "last frame: {last}");
    assert!(
        last.contains("\"status\":\"completed\""),
        "last frame: {last}"
    );
    assert!(
        body.ends_with("\n\n"),
        "event stream must end cleanly after the terminal frame"
    );
    Ok(())
}

#[tokio::test]
async fn web_apply_sse_unknown_job_returns_json_404() -> Result<()> {
    let env = TestEnv::new()?;
    let context = DaemonContext::new(
        env.layout().clone(),
        manifest(),
        Arc::new(ImageDeployer::default()),
    )?;
    let app = app(context);

    let request = request(
        "GET",
        "/api/apply/jobs/apply-never-tracked/events",
        Some("test-token"),
        None,
    )?;
    let response = app.clone().oneshot(request).await?;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(
        header_str(response.headers(), "content-type").starts_with("application/json"),
        "404 body must stay structured JSON: {:?}",
        response.headers()
    );
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
    let value: Value = serde_json::from_slice(&bytes)?;
    assert_eq!(value["code"], "not_found");
    assert!(value["error"].as_str().is_some(), "404 body: {value}");
    Ok(())
}
