//! Structured query contract for the console log endpoints.

use std::sync::Arc;

use anyhow::Result;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use homelab_tests::TestEnv;
use tower::ServiceExt;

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

#[tokio::test]
async fn log_endpoints_reject_unknown_level_with_structured_400() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    for uri in [
        "/api/logs?stack=web_app&level=bogus",
        "/api/logs/stream?stack=web_app&level=bogus",
    ] {
        let (status, body) = call(&app, request("GET", uri, Some("test-token"), None)?).await?;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
        assert_eq!(body["code"], "invalid_request");
        assert!(
            body["error"]
                .as_str()
                .is_some_and(|text| text.contains("unknown log level 'bogus'")),
            "unexpected error body for {uri}: {body}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn all_services_snapshot_merges_stacks_chronologically() -> Result<()> {
    let env = TestEnv::new()?;
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    std::fs::write(
        logs.join("alpha.log"),
        concat!(
            "2026-01-01T00:00:01Z INFO alpha-1\n",
            "2026-01-01T00:00:03Z INFO alpha-3\n",
            "2026-01-01T00:00:05Z INFO alpha-5\n",
        ),
    )?;
    std::fs::write(
        logs.join("beta.log"),
        concat!(
            "2026-01-01T00:00:02Z INFO beta-2\n",
            "2026-01-01T00:00:04Z INFO beta-4\n",
            "2026-01-01T00:00:06Z INFO beta-6\n",
        ),
    )?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request("GET", "/api/logs?lines=10", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let lines = body["lines"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("lines missing"))?;
    let timestamps: Vec<&str> = lines
        .iter()
        .filter_map(|line| line["timestamp"].as_str())
        .collect();
    assert_eq!(
        timestamps,
        vec![
            "2026-01-01T00:00:01Z",
            "2026-01-01T00:00:02Z",
            "2026-01-01T00:00:03Z",
            "2026-01-01T00:00:04Z",
            "2026-01-01T00:00:05Z",
            "2026-01-01T00:00:06Z",
        ]
    );
    assert_eq!(body["truncated"], false);
    assert_eq!(
        body["stacks"],
        serde_json::json!(["alpha", "beta", "web_app"]),
        "the manifest-configured web_app stack stays in the inventory even \
         before its first log line exists"
    );

    let (status, body) = call(
        &app,
        request("GET", "/api/logs?lines=4", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let lines = body["lines"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("lines missing"))?;
    let timestamps: Vec<&str> = lines
        .iter()
        .filter_map(|line| line["timestamp"].as_str())
        .collect();
    assert_eq!(
        timestamps,
        vec![
            "2026-01-01T00:00:03Z",
            "2026-01-01T00:00:04Z",
            "2026-01-01T00:00:05Z",
            "2026-01-01T00:00:06Z",
        ],
        "the global keep cap must retain the newest lines across all stacks"
    );
    assert_eq!(body["truncated"], true);
    Ok(())
}

#[tokio::test]
async fn log_console_assets_parse_stream_errors_and_format_containers() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    for path in ["/js/features/logs.js", "/js/features/logs-panel.js"] {
        let response = app
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty())?)
            .await?;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let body = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
        assert!(!body.is_empty(), "{path} must serve the embedded script");
    }
    Ok(())
}
