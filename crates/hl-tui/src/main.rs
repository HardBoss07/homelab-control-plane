use std::io;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Result;
use clap::Parser;
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use hl_core::PathLayout;
use hl_tui::{DashboardSnapshot, load_snapshot, render_dashboard};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

/// Ratatui live monitor for the homelab control plane.
#[derive(Debug, Parser)]
#[command(
    name = "hl-tui",
    about = "Live terminal dashboard for stack health and logs"
)]
struct Cli {
    /// Homelab root directory. Defaults to `/srv/homelab`.
    #[arg(long)]
    root: Option<PathBuf>,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let layout = cli
        .root
        .clone()
        .map_or_else(PathLayout::system_default, PathLayout::new);

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let result = run(&mut terminal, &layout);
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    result
}

fn run(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>, layout: &PathLayout) -> Result<()> {
    let mut snapshot = load_snapshot(layout)?;
    loop {
        terminal.draw(|frame| render_dashboard(frame, &snapshot))?;

        if !event::poll(Duration::from_millis(250))? {
            continue;
        }
        let Event::Key(key) = event::read()? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }

        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
            KeyCode::Char('r') => snapshot = reload(layout, &snapshot),
            KeyCode::Tab => snapshot.focus_next(),
            KeyCode::Up | KeyCode::Char('k') => snapshot.scroll_logs_up(),
            KeyCode::Down | KeyCode::Char('j') => snapshot.scroll_logs_down(),
            _ => {}
        }
    }
}

fn reload(layout: &PathLayout, fallback: &DashboardSnapshot) -> DashboardSnapshot {
    match load_snapshot(layout) {
        Ok(mut snapshot) => {
            snapshot.logs = fallback.logs.clone();
            snapshot
        }
        Err(error) => {
            eprintln!("refresh failed: {error}");
            fallback.clone()
        }
    }
}
