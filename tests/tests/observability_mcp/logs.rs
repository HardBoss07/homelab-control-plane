use anyhow::Result;
use hl_core::rolling_tail::ROLLING_TAIL_LIMIT_BYTES;
use hl_log::{
    LogFilter, Severity, color_code, format_entry, parse_log_line, sort_entries, validate_since,
};
use hl_mcp::{
    ComposeLogProvider, DockerStatsProvider, FileLogProvider, LogProvider, McpError, StatsProvider,
    parse_cpu_percent, parse_memory_bytes,
};
use homelab_tests::TestEnv;

#[test]
fn parses_severity_and_timestamps() -> Result<()> {
    let info = parse_log_line("web_app", "web-1 | 2026-01-01T00:00:00Z INFO started");
    assert_eq!(info.severity, Severity::Info);
    assert_eq!(info.timestamp.as_deref(), Some("2026-01-01T00:00:00Z"));
    assert_eq!(info.message, "INFO started");
    let warn = parse_log_line("web_app", "2026-01-01T00:00:01Z WARN slow database");
    assert_eq!(warn.severity, Severity::Warn);
    let error = parse_log_line("web_app", "[ERROR] database timeout");
    assert_eq!(error.severity, Severity::Error);
    let plain = parse_log_line("web_app", "listening on port 8080");
    assert_eq!(plain.severity, Severity::Info);
    assert!(plain.timestamp.is_none());
    Ok(())
}

#[test]
fn filters_by_severity_stack_and_regex() -> Result<()> {
    let entries = vec![
        parse_log_line("web_app", "INFO database connected"),
        parse_log_line("web_app", "WARN database latency"),
        parse_log_line("web_app", "ERROR database timeout"),
        parse_log_line("worker", "ERROR database timeout"),
    ];

    let mut filter = LogFilter::new(Severity::Warn).with_pattern("database")?;
    filter.set_stacks(["web_app".to_owned()]);
    let accepted = filter.apply(&entries);
    assert_eq!(accepted.len(), 2);
    assert!(
        accepted
            .iter()
            .all(|entry| entry.severity >= Severity::Warn)
    );
    assert!(accepted.iter().all(|entry| entry.stack == "web_app"));
    assert_eq!(accepted[1].severity, Severity::Error);

    let all_errors = LogFilter::new(Severity::Error).apply(&entries);
    assert_eq!(all_errors.len(), 2);

    let only_worker = LogFilter::new(Severity::Trace).with_pattern("timeout")?;
    let mut only_worker = only_worker;
    only_worker.set_stacks(["worker".to_owned()]);
    assert_eq!(only_worker.apply(&entries).len(), 1);
    Ok(())
}

#[test]
fn formats_with_deterministic_stack_colors() -> Result<()> {
    let entry = parse_log_line("web_app", "2026-01-01T00:00:00Z ERROR boom");
    assert_eq!(color_code("web_app"), color_code("web_app"));
    assert_ne!(color_code("web_app"), color_code("another_stack"));

    let plain = format_entry(&entry, false);
    assert!(plain.contains("web_app"));
    assert!(plain.contains("ERROR"));
    assert!(!plain.contains("\u{1b}["));

    let colored = format_entry(&entry, true);
    assert!(colored.contains("\u{1b}["));
    assert!(colored.contains("ERROR"));
    Ok(())
}

#[test]
fn runtime_env_file_is_only_used_when_present() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    std::fs::create_dir_all(layout.runtime_env_dir())?;
    assert!(hl_log::existing_runtime_env(layout, "media").is_none());

    let env_file = layout.runtime_env_dir().join("media.env");
    std::fs::write(&env_file, "MEDIA_PATH=/srv\n")?;
    assert_eq!(
        hl_log::existing_runtime_env(layout, "media"),
        Some(env_file)
    );
    assert!(hl_log::existing_runtime_env(layout, "other").is_none());
    Ok(())
}

#[test]
fn validates_since_windows() -> Result<()> {
    for valid in ["15m", "2h", "7d", "30s", "1w", "2026-01-01T00:00:00Z"] {
        validate_since(valid)?;
    }
    for invalid in ["", "banana", "10", "5x", "m"] {
        assert!(
            validate_since(invalid).is_err(),
            "{invalid} must be rejected"
        );
    }
    Ok(())
}

#[test]
fn live_provider_stats_parsing_handles_docker_units() {
    assert_eq!(parse_cpu_percent("12.34%"), Some(12.34));
    assert_eq!(parse_cpu_percent("--"), None);
    assert_eq!(parse_memory_bytes("12.5MiB / 2GiB"), 13_107_200);
    assert_eq!(parse_memory_bytes("1GiB / 2GiB"), 1_073_741_824);
    assert_eq!(parse_memory_bytes("512kB / 1MB"), 512_000);
    assert_eq!(parse_memory_bytes("0B / 1GiB"), 0);
}

#[test]
fn live_providers_report_missing_docker_instead_of_empty_success() -> Result<()> {
    let env = TestEnv::new()?;
    let stats = DockerStatsProvider::with_program("homelab-missing-docker-binary");
    assert!(
        stats.stats(&[]).is_err(),
        "a missing Docker executable must be an explicit error"
    );

    let logs = ComposeLogProvider::for_stacks(env.layout(), ["web_app".to_owned()])
        .with_program("homelab-missing-docker-binary");
    assert!(
        logs.recent(Some("web_app"), 10).is_err(),
        "a missing Docker executable must be an explicit error"
    );
    Ok(())
}

#[test]
fn file_log_provider_refuses_symlinked_stack_logs() -> Result<()> {
    let env = TestEnv::new()?;
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    let outside = logs
        .parent()
        .ok_or_else(|| anyhow::anyhow!("logs dir has no parent"))?
        .join("outside.txt");
    std::fs::write(&outside, "OUTSIDE-SECRET must never leak\n")?;
    std::os::unix::fs::symlink(outside, logs.join("web_app.log"))?;

    let provider = FileLogProvider::for_layout(env.layout());
    let log_path = logs.join("web_app.log");
    let error = provider
        .recent(Some("web_app"), 10)
        .expect_err("a symlinked log file must be refused");
    match error {
        McpError::Io { path, source } => {
            assert_eq!(path, log_path);
            assert_ne!(
                source.kind(),
                std::io::ErrorKind::NotFound,
                "refusal must not be reported as a missing file"
            );
        }
        other => anyhow::bail!("expected Io refusal for symlink, got {other:?}"),
    }
    assert!(
        provider.recent(None, 10).is_err(),
        "all-stack log reads must also refuse a planted symlink"
    );
    Ok(())
}

#[test]
fn file_log_provider_reads_bounded_tail_of_oversized_log() -> Result<()> {
    let env = TestEnv::new()?;
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    // A 70 KiB head line pushes the 64 KiB rolling-tail window into its
    // middle. The partial fragment at the cut must be dropped and the
    // complete trailing lines preserved.
    let mut content = String::from("HEAD-PARTIAL ");
    content.push_str(&"h".repeat(70_000));
    content.push('\n');
    content.push_str("TAIL-FIRST trailing line\n");
    content.push_str("TAIL-SECOND trailing line\n");
    std::fs::write(logs.join("web_app.log"), &content)?;

    let provider = FileLogProvider::for_layout(env.layout());
    let lines = provider.recent(Some("web_app"), 10)?;
    assert_eq!(
        lines
            .iter()
            .map(|(_, line)| line.as_str())
            .collect::<Vec<_>>(),
        vec!["TAIL-FIRST trailing line", "TAIL-SECOND trailing line"],
        "the partial head fragment must be dropped and trailing lines kept"
    );
    Ok(())
}

#[test]
fn file_log_provider_keeps_first_line_at_exact_tail_limit() -> Result<()> {
    let env = TestEnv::new()?;
    let logs = env.layout().runtime_dir().join("logs");
    std::fs::create_dir_all(&logs)?;
    let mut content = String::from("FIRST-LINE intact\n");
    let padding = ROLLING_TAIL_LIMIT_BYTES - content.len();
    content.push_str(&"x".repeat(padding));
    assert_eq!(content.len(), ROLLING_TAIL_LIMIT_BYTES);
    std::fs::write(logs.join("web_app.log"), &content)?;

    let provider = FileLogProvider::for_layout(env.layout());
    let lines = provider.recent(Some("web_app"), 10)?;
    assert_eq!(
        lines.first().map(|(_, line)| line.as_str()),
        Some("FIRST-LINE intact"),
        "a file at exactly the tail limit must not be treated as truncated"
    );
    Ok(())
}

#[test]
fn format_entry_includes_container_label() -> Result<()> {
    let entry = parse_log_line("web_app", "nextcloud | 2026-01-01T00:00:00Z INFO started");
    assert_eq!(entry.container.as_deref(), Some("nextcloud"));
    assert!(format_entry(&entry, false).contains("nextcloud"));
    Ok(())
}

#[test]
fn sort_entries_orders_interleaved_containers_stably() -> Result<()> {
    let mut entries = vec![
        parse_log_line("web_app", "web_a | 2026-01-01T00:00:01Z INFO first"),
        parse_log_line("web_app", "web_b | 2026-01-01T00:00:00Z earlier"),
        parse_log_line("web_app", "web_c | 2026-01-01T00:00:01Z same-moment"),
        parse_log_line("web_app", "web_d | plain line"),
    ];
    sort_entries(&mut entries);
    let containers: Vec<_> = entries.into_iter().map(|e| e.container).collect();
    // The untimed entry sorts first; timed entries keep arrival order on ties.
    assert_eq!(containers[0].as_deref(), Some("web_d"));
    assert_eq!(containers[1].as_deref(), Some("web_b"));
    assert_eq!(containers[2].as_deref(), Some("web_a"));
    assert_eq!(containers[3].as_deref(), Some("web_c"));
    Ok(())
}

#[test]
fn classifies_error_phrases_without_a_severity_label() -> Result<()> {
    let defined = parse_log_line("web_app", "web-1 | Command \"upgrade\" is not defined.");
    assert_eq!(defined.severity, Severity::Error);
    let fatal = parse_log_line("web_app", "worker | fatal while migrating schema");
    assert_eq!(fatal.severity, Severity::Error);
    let exception = parse_log_line(
        "web_app",
        "2026-01-01T00:00:00Z Connection exception during sync",
    );
    assert_eq!(exception.severity, Severity::Error);
    let plain = parse_log_line("web_app", "worker | listening on port 8080");
    assert_eq!(plain.severity, Severity::Info);
    Ok(())
}
