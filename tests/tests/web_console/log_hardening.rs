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
async fn log_stream_keeps_trailing_bytes_of_oversized_line() -> Result<()> {
    let env = TestEnv::new()?;
    let context = context(&env, Arc::new(ImageDeployer::default()))?;
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    // A line above the shared 64 KiB cap keeps its trailing bytes instead
    // of being dropped, and the short line that follows still arrives.
    let mut content = String::from("2026-01-01T00:00:00Z INFO HEAD-MARKER ");
    content.push_str(&"z".repeat(250 * 1024));
    content.push_str(" TAIL-MARKER\n");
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
        seen.contains("TAIL-MARKER"),
        "the trailing bytes of an oversized line must be emitted"
    );
    assert!(
        !seen.contains("HEAD-MARKER"),
        "bytes before the trailing cap must be truncated"
    );
    Ok(())
}

#[tokio::test]
async fn log_stream_emits_snapshot_format_with_stack_and_container() -> Result<()> {
    let env = TestEnv::new()?;
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    std::fs::write(
        logs.join("web_app.log"),
        "web_app-web-1 | 2026-01-01T00:00:00Z INFO matching-line\n",
    )?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request(
            "GET",
            "/api/logs?stack=web_app&level=INFO",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["lines"][0]["stack"], "web_app");
    assert_eq!(body["lines"][0]["container"], "web_app-web-1");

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
    read_until(&mut stream, &mut seen, "matching-line").await?;
    assert!(
        seen.contains("2026-01-01T00:00:00Z web_app web_app-web-1 INFO"),
        "stream output must match snapshot fields: {seen}"
    );
    assert!(!seen.contains("[INFO]"), "stream must not use old brackets");
    Ok(())
}

#[tokio::test]
async fn log_stream_refreshes_redactor_after_vault_rotation() -> Result<()> {
    use hl_secrets::VaultIdentity;
    use std::io::Write;

    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    let mut vault = VaultData::new();
    vault.set_stack_secret("web_app", "API_TOKEN", "first-secret");
    hl_secrets::save_vault(layout, &identity, &vault)?;
    let logs = layout.runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    let path = logs.join("web_app.log");
    std::fs::write(&path, "2026-01-01T00:00:00Z INFO first-secret\n")?;
    let context = context(&env, Arc::new(ImageDeployer::default()))?.use_ephemeral_secrets();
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

    let mut rotated = VaultData::new();
    rotated.set_stack_secret("web_app", "API_TOKEN", "second-secret");
    hl_secrets::save_vault(layout, &identity, &rotated)?;
    let mut file = std::fs::OpenOptions::new().append(true).open(&path)?;
    file.write_all(b"2026-01-01T00:00:01Z INFO second-line second-secret\n")?;
    read_until(&mut stream, &mut seen, "second-line").await?;
    assert!(
        !seen.contains("second-secret"),
        "rotated secrets must be redacted without reconnecting: {seen}"
    );
    assert!(
        !seen.contains("first-secret"),
        "initial secret must always be redacted"
    );
    Ok(())
}

#[tokio::test]
async fn log_snapshot_redacts_oversized_line_across_three_chunks() -> Result<()> {
    let env = TestEnv::new()?;
    let mut vault = VaultData::new();
    vault.set_stack_secret("web_app", "API_TOKEN", "boundary-secret-7f3a");
    vault.set_stack_secret("web_app", "DB_PASSWORD", "trailing-secret-9b2c");
    let context = context(&env, Arc::new(ImageDeployer::default()))?.with_vault(vault);
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;

    // A single newline-free line above three 64 KiB read chunks, close to
    // 200 KiB. The earlier-chunk marker sits in the head of chunk 1. The
    // boundary secret starts 6 bytes before the chunk 1 / chunk 2 cut at
    // byte 65536, so it straddles the read boundary. The trailing marker and
    // trailing secret sit inside the final chunk. Backward scanning must drop
    // the head, redact both secrets before truncation, and keep the tail.
    const CHUNK: usize = 64 * 1024;
    let mut line = String::from("2026-01-01T00:00:00Z INFO EARLIER-CHUNK-MARKER ");
    let pad = CHUNK - 6 - line.len();
    line.push_str(&"f".repeat(pad));
    line.push_str("boundary-secret-7f3a");
    let tail = " trailing-secret-9b2c TAIL-MARKER";
    let target = 200 * 1024;
    line.push_str(&"f".repeat(target - line.len() - tail.len()));
    line.push_str(tail);
    std::fs::write(logs.join("web_app.log"), line)?;

    let (status, body) = call(
        &app(context),
        request("GET", "/api/logs?stack=web_app", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let message = body["lines"][0]["message"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("log message missing"))?;
    assert!(
        !message.contains("EARLIER-CHUNK-MARKER"),
        "bytes before the trailing cap must be dropped: {message}"
    );
    assert!(
        !message.contains("boundary-secret-7f3a"),
        "the full boundary secret must not leak: {message}"
    );
    assert!(
        !message.contains("bounda") && !message.contains("ry-secret-7f3a"),
        "neither half of the straddling boundary secret may leak: {message}"
    );
    assert!(
        message.contains("TAIL-MARKER"),
        "the trailing bytes of the oversized line must be kept: {message}"
    );
    assert!(
        !message.contains("trailing-secret-9b2c"),
        "the trailing secret must not appear in plaintext: {message}"
    );
    assert!(
        message.contains("[REDACTED]"),
        "the redaction placeholder must be present: {message}"
    );
    Ok(())
}
