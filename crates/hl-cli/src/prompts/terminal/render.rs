//! Redraw tracking, connector rail notes, and cancel collapse for the editor.

use std::io::Write;

use anyhow::Result;

use super::raw::terminal_columns;
use crate::prompts::ghost::GhostState;
use hl_core::terminal_config::{CONNECTOR, CROSS, Role, paint, rail_enabled, stdout_color_enabled};

/// Draws the gray connector rail that sits left of a continuation line.
fn rail() -> String {
    let columns = std::env::var("COLUMNS")
        .ok()
        .and_then(|value| value.parse().ok())
        .or_else(terminal_columns);
    if !rail_enabled(columns) {
        return String::new();
    }
    format!("{} ", paint(Role::Rail, &CONNECTOR.to_string(), true))
}

/// Tracks the prompt block so redraws and cancels erase exactly the drawn lines.
pub(super) struct Redraw {
    lines_drawn: usize,
}

impl Redraw {
    /// Creates a tracker for a single line prompt block.
    pub(super) fn new() -> Self {
        Self { lines_drawn: 1 }
    }

    /// Erases the drawn block, renders the current prompt flush left, and
    /// updates the tracked line count.
    pub(super) fn draw(&mut self, state: &GhostState) -> Result<()> {
        let mut output = std::io::stdout().lock();
        self.erase(&mut output)?;
        write!(output, "{}", state.render(true))?;
        let columns = state.ghost_columns();
        if columns > 0 {
            write!(output, "\x1b[{columns}D")?;
        }
        output.flush()?;
        self.lines_drawn = 1;
        Ok(())
    }

    /// Erases the drawn block and emits a newline so later errors start clean.
    pub(super) fn collapse(&mut self) -> Result<()> {
        let mut output = std::io::stdout().lock();
        self.erase(&mut output)?;
        write!(output, "\r\n")?;
        output.flush()?;
        Ok(())
    }

    /// Moves to the start of the drawn block and clears it.
    fn erase(&self, output: &mut impl Write) -> Result<()> {
        let up = self.lines_drawn.saturating_sub(1);
        if up > 0 {
            write!(output, "\x1b[{up}A")?;
        }
        // A single line block erases in place; a multi-line block clears downward.
        if self.lines_drawn <= 1 {
            write!(output, "\r\x1b[2K")?;
        } else {
            write!(output, "\r\x1b[J")?;
        }
        Ok(())
    }
}

/// Prints an inline error continuation line with a cross marker.
pub(super) fn note(message: &str) -> Result<()> {
    let mut output = std::io::stdout().lock();
    let text = format!("{} {message}", CROSS);
    let styled = paint(Role::Fail, &text, stdout_color_enabled(false));
    let prefix = rail();
    if prefix.is_empty() {
        write!(output, "\r\n{styled}\r\n")?;
    } else {
        write!(output, "\r\n{prefix}{styled}\r\n")?;
    }
    output.flush()?;
    Ok(())
}
