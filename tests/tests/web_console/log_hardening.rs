//! Prompt 03 regressions: symlink refusal and redaction boundary ordering.

use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use axum::http::StatusCode;
use futures_util::StreamExt;
use hl_secrets::VaultData;
use homelab_tests::TestEnv;
use tower::ServiceExt;

use super::common::{ImageDeployer, app, call, context, request};

/// Plants a `web_app.log` symlink pointing outside the runtime log directory.
fn plant_symlinked_log(env: &TestEnv) -> Result<()> {
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    let outside = logs
        .parent()
        .ok_or_else(|| anyhow::anyhow!("logs dir has no parent"))?
        .join("outside.txt");
    std::fs::write(&outside, "OUTSIDE-SECRET must never leak\n")?;
    std::os::unix::fs::symlink(outside, logs.join("web_app.log"))?;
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

#[tokio::test]
async fn log_snapshot_refuses_symlinked_log_file() -> Result<()> {
    let env = TestEnv::new()?;
    plant_symlinked_log(&env)?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request("GET", "/api/logs?stack=web_app", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !body.to_string().contains("OUTSIDE-SECRET"),
        "a symlinked log file must not be followed"
    );
    Ok(())
}

#[tokio::test]
async fn log_stream_refuses_symlinked_log_file() -> Result<()> {
    let env = TestEnv::new()?;
    plant_symlinked_log(&env)?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let response = app
        .oneshot(request(
            "GET",
            "/api/logs/stream?stack=web_app",
            Some("test-token"),
            None,
        )?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let mut stream = response.into_body().into_data_stream();
    let mut seen = String::new();
    for _ in 0..8 {
        match tokio::time::timeout(Duration::from_millis(200), stream.next()).await {
            Ok(Some(Ok(chunk))) => seen.push_str(&String::from_utf8_lossy(&chunk)),
            Ok(Some(Err(_))) | Ok(None) | Err(_) => break,
        }
    }
    assert!(
        !seen.contains("OUTSIDE-SECRET"),
        "a symlinked log file must not be followed"
    );
    Ok(())
}

#[tokio::test]
async fn log_snapshot_redacts_secret_straddling_truncation() -> Result<()> {
    let env = TestEnv::new()?;
    let mut vault = VaultData::new();
    vault.set_stack_secret("web_app", "API_TOKEN", "hunter2-secret");
    let context = context(&env, Arc::new(ImageDeployer::default()))?.with_vault(vault);
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    // Place the secret so the 64 KiB retention cut lands inside it. The raw
    // line is 26 + 100 + 14 + 65524 = 65664 bytes, so the cut at
    // 65664 - 65536 = 128 raw bytes starts 2 bytes into the secret. After
    // redaction the 14-byte secret becomes a 10-byte placeholder, so the
    // redacted line is 65660 bytes.
    let mut line = String::from("2026-01-01T00:00:00Z INFO ");
    line.push_str(&"a".repeat(100));
    line.push_str("hunter2-secret");
    line.push_str(&"x".repeat(65524));
    std::fs::write(logs.join("web_app.log"), format!("{line}\n"))?;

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
    let message = body["lines"][0]["message"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("log message missing"))?;
    assert!(
        message.contains("[REDACTED]"),
        "the straddling secret must be redacted before truncation"
    );
    assert!(
        !message.contains("hunter2") && !message.contains("er2-secret"),
        "a partial secret fragment must not leak"
    );
    Ok(())
}

#[tokio::test]
async fn log_stream_redacts_secret_across_read_boundary() -> Result<()> {
    let env = TestEnv::new()?;
    let mut vault = VaultData::new();
    vault.set_stack_secret("web_app", "API_TOKEN", "hunter2-secret");
    let context = context(&env, Arc::new(ImageDeployer::default()))?.with_vault(vault);
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    // The first 64 KiB read chunk ends inside the secret, so a chunk-level
    // reader would emit a fragment that bypasses whole-line redaction.
    let mut line = String::from("2026-01-01T00:00:00Z INFO ");
    line.push_str(&"a".repeat(65500));
    line.push_str("hunter2-secret");
    line.push_str(&"x".repeat(10));
    std::fs::write(logs.join("web_app.log"), format!("{line}\n"))?;

    let app = app(context);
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
    read_until(&mut stream, &mut seen, "[REDACTED]").await?;
    assert!(
        !seen.contains("hunter2"),
        "a chunk-boundary secret fragment must not leak"
    );
    Ok(())
}

#[tokio::test]
async fn log_stream_drops_oversized_line_and_keeps_following_line() -> Result<()> {
    let env = TestEnv::new()?;
    let context = context(&env, Arc::new(ImageDeployer::default()))?;
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    // One newline-free run of 250 KiB plus 10 KiB and a newline forms a
    // 260 KiB line, above the 256 KiB MAX_SSE_LINE_BYTES cap. The short line
    // that follows must still be emitted.
    let mut content = "z".repeat(250 * 1024);
    content.push_str(&"y".repeat(10 * 1024));
    content.push('\n');
    content.push_str("after-oversized-line\n");
    std::fs::write(logs.join("web_app.log"), content)?;

    let app = app(context);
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
    read_until(&mut stream, &mut seen, "after-oversized-line").await?;
    assert!(
        !seen.contains("zzzzzzzzzz"),
        "an oversized line must be dropped instead of emitted"
    );
    Ok(())
}
