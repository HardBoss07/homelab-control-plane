//! Redraw tracking, rejection notes, and cancel collapse for the editor.

use std::io::Write;

use anyhow::Result;

use crate::prompts::ghost::GhostState;
use crate::prompts::rejection_line;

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

/// Prints an inline rejection continuation line.
pub(super) fn note(message: &str) -> Result<()> {
    let mut output = std::io::stdout().lock();
    write!(output, "\r\n{}\r\n", rejection_line(message))?;
    output.flush()?;
    Ok(())
}
