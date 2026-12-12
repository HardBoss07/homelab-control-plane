use anyhow::Result;
use hl_log::parse_log_line;
use hl_tui::{
    ContainerUsage, DaemonView, DashboardSnapshot, DeploymentView, Focus, RouteView, StackHealth,
    StackStatus, render_dashboard,
};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

use crate::common::buffer_text;

fn base_snapshot() -> DashboardSnapshot {
    let mut snapshot = DashboardSnapshot::new();
    snapshot.daemon = DaemonView {
        last_reconcile: Some(1_700_000_000),
        last_backup: Some(1_700_000_100),
        last_verify: None,
        verified_snapshots: None,
        os_updates: Default::default(),
    };
    snapshot.stacks = vec![StackHealth {
        name: "web_app".to_owned(),
        status: StackStatus::Running,
        containers: vec![ContainerUsage {
            name: "web_app-web-1".to_owned(),
            cpu_percent: 42.5,
            memory_bytes: 268_435_456,
        }],
    }];
    snapshot.routes = vec![
        RouteView {
            domain: "app.example.com".to_owned(),
            service: "web".to_owned(),
            exposure: "[PUBLIC]".to_owned(),
            path_prefix: None,
        },
        RouteView {
            domain: "admin.example.com".to_owned(),
            service: "web".to_owned(),
            exposure: "[TAILSCALE]".to_owned(),
            path_prefix: Some("/admin".to_owned()),
        },
    ];
    snapshot.deployments = vec![DeploymentView {
        stack: "web_app".to_owned(),
        image: "ghcr.io/owner/web-app:latest".to_owned(),
        digest: "sha256:abcdef0123456789".to_owned(),
        timestamp: 1_700_000_200,
    }];
    snapshot.logs = vec![
        parse_log_line("web_app", "2026-01-01T00:00:00Z INFO started"),
        parse_log_line("web_app", "2026-01-01T00:00:01Z WARN slow"),
    ];
    snapshot
}

fn render(snapshot: &DashboardSnapshot) -> Result<String> {
    let backend = TestBackend::new(140, 40);
    let mut terminal = Terminal::new(backend)?;
    terminal.draw(|frame| render_dashboard(frame, snapshot))?;
    Ok(buffer_text(terminal.backend().buffer()))
}

#[test]
fn renders_health_stats_routes_deployments_and_logs() -> Result<()> {
    let text = render(&base_snapshot())?;
    assert!(text.contains("Stack Health"));
    assert!(text.contains("RUNNING"));
    assert!(text.contains("last_reconcile=1700000000"));
    assert!(text.contains("CPU 42.5%"));
    assert!(text.contains("MEM 256.0 MiB"));
    assert!(text.contains("[PUBLIC]"));
    assert!(text.contains("[TAILSCALE]"));
    assert!(text.contains("app.example.com"));
    assert!(text.contains("/admin"));
    assert!(text.contains("ghcr.io/owner/web-app:latest"));
    assert!(text.contains("started"));
    assert!(text.contains("WARN"));
    Ok(())
}

#[test]
fn log_scroll_offset_changes_visible_lines_and_focus_cycles() -> Result<()> {
    let mut snapshot = base_snapshot();
    snapshot.logs = (0..40)
        .map(|index| parse_log_line("web_app", &format!("INFO log line {index}")))
        .collect();

    let first = render(&snapshot)?;
    assert!(first.contains("log line 0"));
    assert_eq!(snapshot.log_scroll(), 0);

    for _ in 0..5 {
        snapshot.scroll_logs_down();
    }
    assert_eq!(snapshot.log_scroll(), 5);
    let scrolled = render(&snapshot)?;
    assert!(!scrolled.contains("log line 0"));
    assert!(scrolled.contains("log line 5"));

    snapshot.scroll_logs_up();
    snapshot.scroll_logs_up();
    assert_eq!(snapshot.log_scroll(), 3);

    assert_eq!(snapshot.focus, Focus::Health);
    snapshot.focus_next();
    assert_eq!(snapshot.focus, Focus::Stats);
    for _ in 0..4 {
        snapshot.focus_next();
    }
    assert_eq!(snapshot.focus, Focus::Health);
    Ok(())
}
