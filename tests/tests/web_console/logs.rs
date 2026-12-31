use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use axum::http::StatusCode;
use futures_util::StreamExt;
use hl_secrets::VaultData;
use homelab_tests::TestEnv;

use super::common::{ImageDeployer, app, call, context, request};

#[tokio::test]
async fn log_snapshot_redacts_vault_secret_values() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut vault = VaultData::new();
    vault.set_stack_secret("web_app", "API_TOKEN", "hunter2-secret");
    let context = context(&env, Arc::new(ImageDeployer::default()))?.with_vault(vault);
    let logs = layout.runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    std::fs::write(
        logs.join("web_app.log"),
        "2026-01-01T00:00:00Z INFO upstream rejected token=hunter2-secret\n",
    )?;

    let (status, body) = call(
        &app(context),
        request(
            "GET",
            "/api/logs?stack=web_app&level=INFO",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let line = body["lines"][0]["message"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("log message missing"))?;
    assert!(!line.contains("hunter2-secret"));
    assert!(line.contains("[REDACTED]"));
    Ok(())
}

#[tokio::test]
async fn log_snapshot_filters_by_container_window_and_substring() -> Result<()> {
    let env = TestEnv::new()?;
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    std::fs::write(
        logs.join("web_app.log"),
        concat!(
            "web_app-web-1 | 2026-01-01T00:00:00Z INFO Needle in one\n",
            "web_app-db-1 | 2026-01-02T00:00:00Z ERROR needle in two\n",
            "web_app-web-1 | 2026-01-03T00:00:00Z ERROR unrelated\n",
        ),
    )?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request(
            "GET",
            "/api/logs?stack=web_app&container=web-1&pattern=needle&mode=substring\
             &since=2026-01-01T00:00:00Z&until=2026-01-02T00:00:00Z&level=INFO",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let lines = body["lines"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("lines missing"))?;
    assert_eq!(lines.len(), 1, "only the matching container and window");
    assert_eq!(lines[0]["container"], "web_app-web-1");

    let (status, _) = call(
        &app,
        request(
            "GET",
            "/api/logs?pattern=needle&mode=bogus",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    Ok(())
}

#[tokio::test]
async fn log_snapshot_rejects_path_traversal() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, _) = call(
        &app,
        request(
            "GET",
            "/api/logs?stack=..%2f..%2fconfig",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    Ok(())
}

#[tokio::test]
async fn query_string_token_is_not_accepted() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, _) = call(
        &app,
        request("GET", "/api/logs?token=test-token", None, None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    Ok(())
}

async fn read_until(
    stream: &mut axum::body::BodyDataStream,
    seen: &mut String,
    needle: &str,
) -> Result<()> {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !seen.contains(needle) {
            let chunk = stream
                .next()
                .await
                .ok_or_else(|| anyhow::anyhow!("log stream ended"))??;
            seen.push_str(&String::from_utf8_lossy(&chunk));
        }
        Ok::<(), anyhow::Error>(())
    })
    .await
    .map_err(|_| anyhow::anyhow!("timed out waiting for {needle}"))??;
    Ok(())
}

fn append(path: &std::path::Path, text: &str) -> Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new().append(true).open(path)?;
    file.write_all(text.as_bytes())?;
    Ok(())
}

#[tokio::test]
async fn log_inventory_lists_configured_stacks_without_log_files() -> Result<()> {
    let env = TestEnv::new()?;
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    std::fs::write(
        logs.join("alpha.log"),
        "2026-01-01T00:00:00Z INFO alpha\n",
    )?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    // `web_app` is configured in the shared test manifest but has no `.log`
    // file yet, so the inventory must still list it for the console dropdown.
    let (status, body) = call(
        &app,
        request("GET", "/api/logs?lines=5", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["stacks"], serde_json::json!(["alpha", "web_app"]));
    assert_eq!(body["truncated"], false);

    // Filtering to a configured stack without a log file is a valid query and
    // simply yields no lines.
    let (status, body) = call(
        &app,
        request(
            "GET",
            "/api/logs?stack=web_app&lines=5",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert!(
        body["lines"]
            .as_array()
            .is_some_and(|lines| lines.is_empty()),
        "a configured stack without a log file yields no lines"
    );
    assert_eq!(body["stacks"], serde_json::json!(["alpha", "web_app"]));
    Ok(())
}

#[tokio::test]
async fn log_stream_handles_partial_lines_and_truncation() -> Result<()> {
    use tower::ServiceExt;

    let env = TestEnv::new()?;
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    let path = logs.join("web_app.log");
    std::fs::write(&path, "2026-01-01T00:00:00Z INFO first-line\n")?;

    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let response = app
        .oneshot(request(
            "GET",
            "/api/logs/stream?stack=web_app&level=INFO",
            Some("test-token"),
            None,
        )?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let mut stream = response.into_body().into_data_stream();
    let mut seen = String::new();
    read_until(&mut stream, &mut seen, "first-line").await?;

    append(&path, "2026-01-01T00:00:01Z INFO second-line")?;
    let quiet = tokio::time::timeout(Duration::from_secs(2), stream.next()).await;
    assert!(quiet.is_err(), "partial line must stay unread");

    append(&path, "\n")?;
    read_until(&mut stream, &mut seen, "second-line").await?;

    std::fs::write(&path, "2026-01-01T00:00:02Z INFO third-line\n")?;
    read_until(&mut stream, &mut seen, "third-line").await?;
    Ok(())
}
