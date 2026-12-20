//! Tail-first log snapshot over a large file with bounded memory growth.

use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use homelab_tests::TestEnv;

use super::common::{ImageDeployer, app, call, context, request};

fn vm_hwm_bytes() -> Result<u64> {
    let text = std::fs::read_to_string("/proc/self/status")?;
    let value = text
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .ok_or_else(|| anyhow::anyhow!("VmHWM missing from /proc/self/status"))?;
    let kib: u64 = value
        .split_whitespace()
        .next()
        .ok_or_else(|| anyhow::anyhow!("VmHWM value missing"))?
        .parse()?;
    Ok(kib * 1024)
}

#[tokio::test]
async fn snapshot_reads_tail_of_large_log_with_bounded_memory() -> Result<()> {
    let env = TestEnv::new()?;
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    let path = logs.join("web_app.log");
    let accent = '\u{00e9}';
    let mut tail_errors = Vec::new();
    {
        use std::io::Write;
        let mut file = std::io::BufWriter::new(std::fs::File::create(&path)?);
        let filler = format!("2026-01-01T00:00:00Z INFO filler {}\n", "x".repeat(900));
        let block = filler.repeat(100);
        for _ in 0..200 {
            file.write_all(block.as_bytes())?;
        }
        for index in 0..500 {
            if index % 2 == 0 {
                writeln!(
                    file,
                    "2026-01-01T00:00:00Z INFO tail-info-{index:03} {}",
                    "i".repeat(80)
                )?;
            } else {
                let marker = format!("tail-hit-{index:03}");
                writeln!(
                    file,
                    "2026-01-01T00:00:00Z ERROR {marker} caf{accent} {}",
                    "\u{00e9}".repeat(20)
                )?;
                tail_errors.push(marker);
            }
        }
        file.flush()?;
    }
    let size = std::fs::metadata(&path)?.len();
    assert!(
        (10 * 1024 * 1024..50 * 1024 * 1024).contains(&size),
        "fixture size {size} must be between 10 and 50 MB"
    );
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let before = vm_hwm_bytes()?;
    let (status, body) = call(
        &app,
        request(
            "GET",
            "/api/logs?stack=web_app&level=ERROR&pattern=tail-hit&mode=substring&lines=200",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    let after = vm_hwm_bytes()?;
    assert_eq!(status, StatusCode::OK);
    let growth = after.saturating_sub(before);
    assert!(
        growth <= 8 * 1024 * 1024,
        "snapshot grew VmHWM by {growth} bytes for a {size}-byte log"
    );
    let lines = body["lines"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("lines missing"))?;
    assert_eq!(lines.len(), 200);
    let expected = &tail_errors[tail_errors.len() - 200..];
    let expected_accent = format!("caf{accent}");
    for (entry, marker) in lines.iter().zip(expected) {
        assert_eq!(entry["severity"], "ERROR");
        let message = entry["message"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("log message missing"))?;
        assert!(message.contains(marker.as_str()));
        assert!(message.contains(&expected_accent));
    }
    Ok(())
}

#[tokio::test]
async fn snapshot_bounds_memory_for_huge_newline_free_line() -> Result<()> {
    let env = TestEnv::new()?;
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    let path = logs.join("web_app.log");
    {
        use std::io::Write;
        let mut file = std::io::BufWriter::new(std::fs::File::create(&path)?);
        let block = vec![b'x'; 64 * 1024];
        for _ in 0..168 {
            file.write_all(&block)?;
        }
        file.write_all(b"\n")?;
        for index in 0..20 {
            writeln!(file, "2026-01-01T00:00:00Z ERROR huge-line-tail-{index:03}")?;
        }
        file.flush()?;
    }
    let size = std::fs::metadata(&path)?.len();
    assert!(
        size > 10 * 1024 * 1024,
        "fixture size {size} must exceed 10 MB"
    );
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let before = vm_hwm_bytes()?;
    let started = tokio::time::Instant::now();
    let (status, body) = call(
        &app,
        request(
            "GET",
            "/api/logs?stack=web_app&level=ERROR&pattern=huge-line-tail&mode=substring&lines=200",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    let elapsed = started.elapsed();
    let after = vm_hwm_bytes()?;
    assert_eq!(status, StatusCode::OK);
    let growth = after.saturating_sub(before);
    assert!(
        growth <= 8 * 1024 * 1024,
        "snapshot grew VmHWM by {growth} bytes for a {size}-byte log"
    );
    assert!(
        elapsed < std::time::Duration::from_secs(5),
        "snapshot took {elapsed:?}"
    );
    let lines = body["lines"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("lines missing"))?;
    assert_eq!(lines.len(), 20);
    assert!(
        lines[19]["message"]
            .as_str()
            .is_some_and(|message| { message.contains("huge-line-tail-019") })
    );
    Ok(())
}

#[tokio::test]
async fn snapshot_oversized_line_keeps_only_trailing_bytes() -> Result<()> {
    let env = TestEnv::new()?;
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    let path = logs.join("web_app.log");
    {
        use std::io::Write;
        let mut file = std::io::BufWriter::new(std::fs::File::create(&path)?);
        file.write_all(b"2026-01-01T00:00:00Z INFO HEAD-MARKER ")?;
        let block = vec![b'x'; 64 * 1024];
        for _ in 0..4 {
            file.write_all(&block)?;
        }
        file.write_all(b" TAIL-MARKER\n")?;
        file.flush()?;
    }
    let size = std::fs::metadata(&path)?.len();
    assert!(size > 256 * 1024, "fixture size {size} must exceed 256 KiB");
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, body) = call(
        &app,
        request(
            "GET",
            "/api/logs?stack=web_app&pattern=TAIL-MARKER&mode=substring&lines=10",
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
    assert!(message.contains("TAIL-MARKER"));
    assert!(!message.contains("HEAD-MARKER"));
    assert!(
        message.len() <= 64 * 1024,
        "message length {} exceeds the retention cap",
        message.len()
    );
    Ok(())
}
