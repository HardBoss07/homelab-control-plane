//! Structured query contract for the console log endpoints.

use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use homelab_tests::TestEnv;

use super::common::{ImageDeployer, app, call, context, request};

#[tokio::test]
async fn log_snapshot_rejects_invalid_regex_with_structured_error() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request(
            "GET",
            "/api/logs?stack=web_app&pattern=%5B&mode=regex",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "invalid_regex");
    assert_eq!(body["field"], "pattern");
    assert_eq!(body["title"], "Invalid regular expression");
    assert!(
        body["remediation"]
            .as_str()
            .is_some_and(|text| text.contains("substring")),
        "the remediation must point at the safe substring fallback"
    );
    assert!(
        body["error"]
            .as_str()
            .is_some_and(|text| text.contains("regular expression")),
        "the error message must name the regex failure"
    );
    Ok(())
}

#[tokio::test]
async fn log_snapshot_reports_inventory_and_truncation() -> Result<()> {
    let env = TestEnv::new()?;
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    std::fs::write(
        logs.join("web_app.log"),
        concat!(
            "2026-01-01T00:00:00Z INFO first\n",
            "2026-01-01T00:00:01Z INFO second\n",
            "2026-01-01T00:00:02Z INFO third\n",
        ),
    )?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request(
            "GET",
            "/api/logs?stack=web_app&lines=2",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let lines = body["lines"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("lines missing"))?;
    assert_eq!(lines.len(), 2, "the line cap must bound the result");
    assert_eq!(body["truncated"], true);
    assert_eq!(body["stacks"], serde_json::json!(["web_app"]));

    let (status, body) = call(
        &app,
        request(
            "GET",
            "/api/logs?stack=web_app&lines=10",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let lines = body["lines"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("lines missing"))?;
    assert_eq!(lines.len(), 3, "the full tail fits under a higher cap");
    assert_eq!(body["truncated"], false);

    // Exactly `lines` matching entries were present, so nothing was dropped.
    let (status, body) = call(
        &app,
        request(
            "GET",
            "/api/logs?stack=web_app&lines=3",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let lines = body["lines"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("lines missing"))?;
    assert_eq!(lines.len(), 3);
    assert_eq!(body["truncated"], false);

    // `lines=0` is the cheap service probe: no lines, inventory intact.
    let (status, body) = call(
        &app,
        request("GET", "/api/logs?lines=0", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["lines"]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("lines missing"))?
            .len(),
        0
    );
    assert_eq!(body["stacks"], serde_json::json!(["web_app"]));
    assert_eq!(body["truncated"], false);
    Ok(())
}
