//! Bounded SSE log streaming regressions: read volume, rotation, bursts, UTF-8.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use axum::http::StatusCode;
use futures_util::StreamExt;
use homelab_tests::TestEnv;
use tower::ServiceExt;

use super::common::{ImageDeployer, app, context, request};

fn rchar() -> Result<u64> {
    let text = std::fs::read_to_string("/proc/self/io")?;
    let value = text
        .lines()
        .find_map(|line| line.strip_prefix("rchar:"))
        .ok_or_else(|| anyhow::anyhow!("rchar missing from /proc/self/io"))?;
    Ok(value.trim().parse()?)
}

fn append_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new().append(true).open(path)?;
    file.write_all(bytes)?;
    Ok(())
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

async fn read_until_bytes(
    stream: &mut axum::body::BodyDataStream,
    seen: &mut Vec<u8>,
    needle: &[u8],
) -> Result<()> {
    tokio::time::timeout(Duration::from_secs(10), async {
        while !contains(seen, needle) {
            let chunk = stream
                .next()
                .await
                .ok_or_else(|| anyhow::anyhow!("log stream ended"))??;
            seen.extend_from_slice(&chunk);
        }
        Ok::<(), anyhow::Error>(())
    })
    .await
    .map_err(|_| anyhow::anyhow!("timed out waiting for {}", String::from_utf8_lossy(needle)))??;
    Ok(())
}

async fn open_stream(env: &TestEnv, query: &str) -> Result<axum::body::BodyDataStream> {
    let app = app(context(env, Arc::new(ImageDeployer::default()))?);
    let uri = format!("/api/logs/stream?stack=web_app&{query}");
    let response = app
        .oneshot(request("GET", &uri, Some("test-token"), None)?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    Ok(response.into_body().into_data_stream())
}

fn log_path(env: &TestEnv) -> Result<std::path::PathBuf> {
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    Ok(logs.join("web_app.log"))
}

#[tokio::test]
async fn stream_tick_reads_bounded_bytes_from_large_log() -> Result<()> {
    let env = TestEnv::new()?;
    let path = log_path(&env)?;
    {
        use std::io::Write;
        let mut file = std::io::BufWriter::new(std::fs::File::create(&path)?);
        writeln!(file, "2026-01-01T00:00:00Z INFO rchar-marker")?;
        let filler = format!("2026-01-01T00:00:01Z INFO filler-{}", "x".repeat(900));
        for index in 0..9200 {
            writeln!(file, "{filler}-{index}")?;
        }
        file.flush()?;
    }
    let size = std::fs::metadata(&path)?.len();
    assert!(size > 8 * 1024 * 1024, "large fixture: {size}");
    let mut stream = open_stream(&env, "level=INFO").await?;
    let before = rchar()?;
    let mut seen = Vec::new();
    read_until_bytes(&mut stream, &mut seen, b"rchar-marker").await?;
    let after = rchar()?;
    let delta = after.saturating_sub(before);
    assert!(
        delta < 2 * 1024 * 1024,
        "one stream tick read {delta} bytes from a {size}-byte log"
    );
    Ok(())
}

#[tokio::test]
async fn stream_defers_incomplete_utf8_until_newline() -> Result<()> {
    let env = TestEnv::new()?;
    let path = log_path(&env)?;
    std::fs::write(&path, "2026-01-01T00:00:00Z INFO initial-line\n")?;
    let mut stream = open_stream(&env, "level=INFO").await?;
    let mut seen = Vec::new();
    read_until_bytes(&mut stream, &mut seen, b"initial-line").await?;
    let accent = "\u{00e9}".as_bytes();
    append_bytes(&path, b"2026-01-01T00:00:01Z INFO split-caf")?;
    append_bytes(&path, &accent[..1])?;
    let quiet = tokio::time::timeout(Duration::from_millis(1200), stream.next()).await;
    match quiet {
        Ok(Some(chunk)) => seen.extend_from_slice(&chunk?),
        Ok(None) => return Err(anyhow::anyhow!("stream ended before newline")),
        Err(_) => {}
    }
    assert!(
        !contains(&seen, b"split-caf"),
        "partial multibyte line must wait for its newline"
    );
    append_bytes(&path, &accent[1..])?;
    append_bytes(&path, b"-tail\n")?;
    read_until_bytes(&mut stream, &mut seen, "split-caf\u{00e9}-tail".as_bytes()).await?;
    Ok(())
}

#[tokio::test]
async fn stream_drains_burst_larger_than_one_tick_cap_in_order() -> Result<()> {
    let env = TestEnv::new()?;
    let path = log_path(&env)?;
    {
        use std::io::Write;
        let mut file = std::io::BufWriter::new(std::fs::File::create(&path)?);
        let pad = "p".repeat(900);
        for index in 0..90 {
            writeln!(file, "2026-01-01T00:00:00Z INFO burst-{index:03} {pad}")?;
        }
        file.flush()?;
    }
    let size = std::fs::metadata(&path)?.len();
    assert!(size > 64 * 1024, "burst must exceed the stream read cap");
    let mut stream = open_stream(&env, "level=INFO").await?;
    let mut seen = Vec::new();
    read_until_bytes(&mut stream, &mut seen, b"burst-089").await?;
    let text = String::from_utf8_lossy(&seen);
    let mut cursor = 0;
    for index in 0..90 {
        let marker = format!("burst-{index:03}");
        let position = text[cursor..]
            .find(&marker)
            .map(|offset| cursor + offset)
            .ok_or_else(|| anyhow::anyhow!("missing {marker} in stream"))?;
        cursor = position + marker.len();
    }
    assert_eq!(
        text.matches("burst-").count(),
        90,
        "burst lines must be delivered once and in order"
    );
    Ok(())
}

#[tokio::test]
async fn stream_keeps_invalid_byte_and_split_utf8_boundary() -> Result<()> {
    let env = TestEnv::new()?;
    let path = log_path(&env)?;
    // 0xFF sits at offset 100; the accented character starts at 65635 so its
    // bytes straddle the boundary an early split at 0xFF would land on.
    let mut line = vec![b'a'; 65_632];
    line[100] = 0xFF;
    line.extend_from_slice("caf\u{00e9}boundary-end".as_bytes());
    line.extend(std::iter::repeat_n(b'z', 200 * 1024 - line.len()));
    line.push(b'\n');
    std::fs::write(&path, &line)?;
    let mut stream = open_stream(&env, "level=INFO").await?;
    let mut seen = Vec::new();
    read_until_bytes(&mut stream, &mut seen, "caf\u{00e9}boundary-end".as_bytes()).await?;
    Ok(())
}

#[tokio::test]
async fn stream_keeps_utf8_character_split_across_read_cap() -> Result<()> {
    let env = TestEnv::new()?;
    let path = log_path(&env)?;
    // 0xC3 at index 65_535 and 0xA9 at 65_536 straddle the read cap.
    let mut line = vec![b'a'; 65_535];
    line.extend_from_slice("\u{00e9}split-cap-marker\n".as_bytes());
    std::fs::write(&path, &line)?;
    let mut stream = open_stream(&env, "level=INFO").await?;
    let mut seen = Vec::new();
    read_until_bytes(&mut stream, &mut seen, b"split-cap-marker").await?;
    assert!(contains(&seen, "\u{00e9}split-cap-marker".as_bytes()));
    assert!(!contains(&seen, "\u{FFFD}".as_bytes()));
    Ok(())
}

#[tokio::test]
async fn stream_catches_up_filtered_backlog_without_sleeping() -> Result<()> {
    let env = TestEnv::new()?;
    let path = log_path(&env)?;
    {
        use std::io::Write;
        let mut file = std::io::BufWriter::new(std::fs::File::create(&path)?);
        let filler = format!("2026-01-01T00:00:00Z INFO filler-{}", "x".repeat(900));
        for index in 0..320 {
            writeln!(file, "{filler}-{index}")?;
        }
        writeln!(file, "2026-01-01T00:00:01Z ERROR backlog-error-marker")?;
        file.flush()?;
    }
    let size = std::fs::metadata(&path)?.len();
    assert!(size > 256 * 1024, "backlog must exceed 256 KiB: {size}");
    let mut stream = open_stream(&env, "level=ERROR").await?;
    let started = tokio::time::Instant::now();
    let mut seen = Vec::new();
    read_until_bytes(&mut stream, &mut seen, b"backlog-error-marker").await?;
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(1),
        "filtered backlog catch-up took {elapsed:?}"
    );
    Ok(())
}

#[tokio::test]
async fn stream_reopens_rotated_file_and_resets_on_truncation() -> Result<()> {
    let env = TestEnv::new()?;
    let path = log_path(&env)?;
    std::fs::write(&path, "2026-01-01T00:00:00Z INFO before-rotation\n")?;
    let mut stream = open_stream(&env, "level=INFO").await?;
    let mut seen = Vec::new();
    read_until_bytes(&mut stream, &mut seen, b"before-rotation").await?;
    let rotated = path.with_extension("log.1");
    std::fs::rename(&path, &rotated)?;
    std::fs::write(
        &path,
        format!(
            "2026-01-01T00:00:01Z INFO after-rotation {}\n",
            "r".repeat(80)
        ),
    )?;
    read_until_bytes(&mut stream, &mut seen, b"after-rotation").await?;
    std::fs::write(&path, "2026-01-01T00:00:02Z INFO trunc\n")?;
    read_until_bytes(&mut stream, &mut seen, b"trunc").await?;
    Ok(())
}
