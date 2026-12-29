//! Ratatui rendering of the live dashboard snapshot.

use hl_core::terminal_config::{Role, color_enabled};
use hl_core::{BYTES_PER_GIB, BYTES_PER_MIB, SEVERITY_COLUMN_WIDTH, STACK_COLUMN_WIDTH};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Gauge, Paragraph};

use crate::dashboard::{DashboardSnapshot, Focus, StackStatus};

/// Builds a ratatui style for a semantic role, honoring the NO_COLOR policy.
/// Colors on map to theme-adaptive named colors; colors off use the default.
fn role_style(role: Role) -> Style {
    if !color_enabled(false) {
        return Style::default();
    }
    Style::default().fg(match role.ansi_color() {
        31 => Color::Red,
        32 => Color::Green,
        33 => Color::Yellow,
        35 => Color::Magenta,
        36 => Color::Cyan,
        _ => Color::DarkGray,
    })
}

/// Renders every dashboard section into the terminal frame.
pub fn render_dashboard(frame: &mut Frame, snapshot: &DashboardSnapshot) {
    let rows = Layout::vertical([
        Constraint::Length(8),
        Constraint::Min(7),
        Constraint::Min(7),
        Constraint::Min(10),
    ])
    .split(frame.area());

    render_health(frame, rows[0], snapshot);
    render_stats(frame, rows[1], snapshot);
    render_routes(frame, rows[2], snapshot);
    render_bottom(frame, rows[3], snapshot);
}

fn pane_title(base: &str, focused: bool) -> String {
    if focused {
        format!("{base} *")
    } else {
        base.to_owned()
    }
}

fn status_style(status: StackStatus) -> Style {
    match status {
        StackStatus::Running => role_style(Role::Ok),
        StackStatus::Stopped => role_style(Role::Fail),
        StackStatus::Degraded => role_style(Role::Warn),
    }
}

fn render_health(frame: &mut Frame, area: Rect, snapshot: &DashboardSnapshot) {
    let mut lines = Vec::new();
    for stack in &snapshot.stacks {
        lines.push(Line::from(vec![
            Span::styled(
                format!("{:<18}", stack.name),
                Style::default().add_modifier(Modifier::BOLD),
            ),
            Span::styled(stack.status.label(), status_style(stack.status)),
        ]));
    }
    if lines.is_empty() {
        lines.push(Line::from("no managed stacks"));
    }
    lines.push(Line::from(format!(
        "daemon  last_reconcile={}  last_backup={}  last_verify={}  snapshots={}",
        timestamp(snapshot.daemon.last_reconcile),
        timestamp(snapshot.daemon.last_backup),
        timestamp(snapshot.daemon.last_verify),
        optional_count(snapshot.daemon.verified_snapshots)
    )));
    let updates = snapshot.daemon.os_updates;
    lines.push(Line::from(format!(
        "host    reboot_required={}  pending_updates={}  security_updates={}",
        updates.reboot_required,
        optional_count(updates.pending_updates),
        optional_count(updates.security_updates)
    )));

    let title = pane_title("Stack Health", snapshot.focus == Focus::Health);
    frame.render_widget(
        Paragraph::new(lines).block(Block::bordered().title(title)),
        area,
    );
}
fn render_stats(frame: &mut Frame, area: Rect, snapshot: &DashboardSnapshot) {
    let title = pane_title("CPU / Memory", snapshot.focus == Focus::Stats);
    let block = Block::bordered().title(title);
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let mut rows: Vec<Rect> = Vec::new();
    let mut constraints = Vec::new();
    for stack in &snapshot.stacks {
        for _ in &stack.containers {
            constraints.push(Constraint::Length(2));
        }
    }
    if constraints.is_empty() {
        frame.render_widget(
            Paragraph::new("no container metrics").style(role_style(Role::Muted)),
            inner,
        );
        return;
    }
    rows.extend(Layout::vertical(constraints).split(inner).iter().copied());
    let mut index = 0;
    for stack in &snapshot.stacks {
        for container in &stack.containers {
            let Some(row) = rows.get(index) else {
                return;
            };
            let cpu_ratio = (container.cpu_percent / 100.0).clamp(0.0, 1.0);
            let memory_ratio =
                (container.memory_bytes as f64 / BYTES_PER_GIB as f64).clamp(0.0, 1.0);
            frame.render_widget(
                Gauge::default()
                    .gauge_style(role_style(Role::Info))
                    .ratio(cpu_ratio)
                    .label(format!(
                        "{} CPU {:.1}%",
                        container.name, container.cpu_percent
                    )),
                Rect { height: 1, ..*row },
            );
            frame.render_widget(
                Gauge::default()
                    .gauge_style(role_style(Role::Accent))
                    .ratio(memory_ratio)
                    .label(format!(
                        "{} MEM {}",
                        container.name,
                        human_bytes(container.memory_bytes)
                    )),
                Rect {
                    y: row.y.saturating_add(1),
                    height: 1,
                    ..*row
                },
            );
            index += 1;
        }
    }
}
fn render_routes(frame: &mut Frame, area: Rect, snapshot: &DashboardSnapshot) {
    let mut lines = Vec::new();
    for route in &snapshot.routes {
        let badge_style = exposure_style(&route.exposure);
        let mut spans = vec![
            Span::styled(format!("{:<13}", route.exposure), badge_style),
            Span::raw(format!("{:<32}", route.domain)),
            Span::raw(route.service.to_string()),
        ];
        if let Some(prefix) = &route.path_prefix {
            spans.push(Span::raw(format!(" path={prefix}")));
        }
        lines.push(Line::from(spans));
    }
    if lines.is_empty() {
        lines.push(Line::from("no configured routes"));
    }
    let title = pane_title("Routes", snapshot.focus == Focus::Routes);
    frame.render_widget(
        Paragraph::new(lines).block(Block::bordered().title(title)),
        area,
    );
}

fn render_bottom(frame: &mut Frame, area: Rect, snapshot: &DashboardSnapshot) {
    let columns =
        Layout::horizontal([Constraint::Percentage(40), Constraint::Percentage(60)]).split(area);

    let mut deployments = Vec::new();
    for deployment in &snapshot.deployments {
        deployments.push(Line::from(format!(
            "{:<14} {:<10} {}",
            deployment.stack,
            short_digest(&deployment.digest),
            deployment.image
        )));
    }
    if deployments.is_empty() {
        deployments.push(Line::from("no recorded deployments"));
    }
    let title = pane_title("Recent Deployments", snapshot.focus == Focus::Deployments);
    frame.render_widget(
        Paragraph::new(deployments).block(Block::bordered().title(title)),
        columns[0],
    );

    let log_title = pane_title("Container Logs", snapshot.focus == Focus::Logs);
    let block = Block::bordered().title(log_title);
    let inner = block.inner(columns[1]);
    let height = inner.height as usize;
    let mut log_lines = Vec::new();
    for entry in snapshot.visible_logs(height) {
        log_lines.push(Line::from(format!(
            "{stack:<stack_width$} {severity:<severity_width$} {message}",
            stack = entry.stack,
            stack_width = STACK_COLUMN_WIDTH,
            severity = entry.severity.label(),
            severity_width = SEVERITY_COLUMN_WIDTH,
            message = entry.message
        )));
    }
    if log_lines.is_empty() {
        log_lines.push(Line::from("no log lines"));
    }
    frame.render_widget(Paragraph::new(log_lines).block(block), columns[1]);
}
fn exposure_style(exposure: &str) -> Style {
    if !color_enabled(false) {
        return Style::default().add_modifier(Modifier::BOLD);
    }
    let color = match exposure {
        "[PUBLIC]" => Color::LightRed,
        "[ZERO-TRUST]" => Color::LightYellow,
        "[TAILSCALE]" => Color::LightCyan,
        _ => Color::DarkGray,
    };
    Style::default().fg(color).add_modifier(Modifier::BOLD)
}
fn timestamp(value: Option<u64>) -> String {
    value.map_or_else(|| "-".to_owned(), |seconds| seconds.to_string())
}
fn optional_count<T: std::fmt::Display>(value: Option<T>) -> String {
    value.map_or_else(|| "-".to_owned(), |count| count.to_string())
}
fn human_bytes(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / BYTES_PER_MIB as f64)
}
fn short_digest(digest: &str) -> String {
    let trimmed = digest.trim_start_matches("sha256:");
    let short: String = trimmed.chars().take(10).collect();
    if short.is_empty() {
        "-".to_owned()
    } else {
        short
    }
}
