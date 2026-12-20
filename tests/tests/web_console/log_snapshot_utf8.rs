//! Snapshot UTF-8 decoding across a backward read chunk boundary.

use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use homelab_tests::TestEnv;

use super::common::{ImageDeployer, app, call, context, request};

#[tokio::test]
async fn snapshot_preserves_utf8_split_across_chunk_boundary() -> Result<()> {
    let env = TestEnv::new()?;
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    let path = logs.join("web_app.log");
    let accent = '\u{00e9}';
    let special = format!("2026-01-01T00:00:00Z INFO boundary-caf{accent}-end\n");
    let accent_start = special
        .find(accent)
        .ok_or_else(|| anyhow::anyhow!("accent missing from fixture line"))?;
    let special_len = special.len();
    let suffix_len = 65_536 + accent_start + 1 - special_len;
    let mut content = Vec::new();
    for index in 0..64 {
        let line = format!("2026-01-01T00:00:00Z INFO prefix-{index}\n");
        content.extend_from_slice(line.as_bytes());
    }
    let prefix_len = content.len();
    content.extend_from_slice(special.as_bytes());
    let unit = b"2026-01-01T00:00:00Z INFO suffix-line\n";
    let mut suffix = Vec::with_capacity(suffix_len);
    while suffix.len() + unit.len() < suffix_len {
        suffix.extend_from_slice(unit);
    }
    let remaining = suffix_len - suffix.len();
    suffix.extend(std::iter::repeat_n(b'x', remaining - 1));
    suffix.push(b'\n');
    assert_eq!(suffix.len(), suffix_len);
    content.extend_from_slice(&suffix);
    let total = content.len() as u64;
    assert_eq!(
        total - 65_536,
        (prefix_len + accent_start + 1) as u64,
        "chunk boundary must fall inside the UTF-8 accent bytes"
    );
    std::fs::write(&path, &content)?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, body) = call(
        &app,
        request(
            "GET",
            "/api/logs?stack=web_app&level=INFO&pattern=boundary-caf&mode=substring&lines=10",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let lines = body["lines"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("lines missing"))?;
    assert_eq!(lines.len(), 1);
    let message = lines[0]["message"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("log message missing"))?;
    assert!(message.contains(&format!("boundary-caf{accent}-end")));
    Ok(())
}
