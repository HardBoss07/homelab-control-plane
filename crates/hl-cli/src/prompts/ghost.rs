//! Pure state machine and rendering for ghost-text terminal input.

use hl_core::terminal_config::{CHECK, PROMPT, Role, TAG_DEFAULT, TAG_HINT, paint};

/// Outcome of pressing Enter in a ghost-text prompt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnterAction {
    /// The ghost text was copied into the buffer and must be edited or
    /// submitted with a second Enter.
    Accepted,
    /// The current buffer value is ready for validation and submission.
    Submit(String),
}

/// Action for a parsed CSI escape sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CsiAction {
    /// Delete key: clear the ghost text or remove the last character.
    Delete,
    /// Navigation or other CSI key: ignore without aborting.
    Ignore,
}

/// Returns the UTF-8 sequence width for a lead byte, or `None` when invalid.
#[must_use]
pub fn utf8_lead_width(byte: u8) -> Option<usize> {
    match byte {
        0x00..=0x7F => Some(1),
        0xC2..=0xDF => Some(2),
        0xE0..=0xEF => Some(3),
        0xF0..=0xF4 => Some(4),
        _ => None,
    }
}

/// Classifies the bytes after `ESC [` through the final byte.
#[must_use]
pub fn classify_csi(sequence: &[u8]) -> CsiAction {
    if sequence == b"3~" {
        CsiAction::Delete
    } else {
        CsiAction::Ignore
    }
}

/// Editable input buffer paired with dim-italic ghost hint or default text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GhostState {
    label: String,
    ghost: Option<String>,
    accept_ghost: bool,
    buffer: String,
    ghost_visible: bool,
}

impl GhostState {
    /// Creates an empty buffer with optional ghost text.
    ///
    /// When `accept_ghost` is true, the first Enter accepts the ghost text
    /// into the editable buffer and the second Enter submits it.
    #[must_use]
    pub fn new(label: impl Into<String>, ghost: Option<&str>, accept_ghost: bool) -> Self {
        let ghost = ghost
            .filter(|value| !value.trim().is_empty())
            .map(str::to_owned);
        let ghost_visible = ghost.is_some();
        Self {
            label: label.into(),
            ghost,
            accept_ghost,
            buffer: String::new(),
            ghost_visible,
        }
    }

    /// Returns the prompt label.
    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    /// Returns the current editable buffer.
    #[must_use]
    pub fn buffer(&self) -> &str {
        &self.buffer
    }

    /// Returns the informational hint, if any.
    #[must_use]
    pub fn hint(&self) -> Option<&str> {
        self.ghost.as_deref().filter(|_| !self.accept_ghost)
    }

    /// Returns the accepted default ghost text, if any.
    #[must_use]
    pub fn default_value(&self) -> Option<&str> {
        self.ghost.as_deref().filter(|_| self.accept_ghost)
    }

    /// Returns true when the ghost text is currently drawn after the cursor.
    #[must_use]
    pub fn ghost_visible(&self) -> bool {
        self.ghost_visible && self.ghost.is_some()
    }

    /// Appends one character and clears the ghost text.
    pub fn insert_char(&mut self, character: char) {
        self.buffer.push(character);
        self.ghost_visible = false;
    }

    /// Removes the last character and keeps the ghost text cleared.
    pub fn backspace(&mut self) {
        self.buffer.pop();
        self.ghost_visible = false;
    }

    /// Clears visible ghost text without changing the editable buffer.
    pub fn dismiss_ghost(&mut self) {
        self.ghost_visible = false;
    }

    /// Clears the editable buffer and keeps the ghost text cleared.
    pub fn clear(&mut self) {
        self.buffer.clear();
        self.ghost_visible = false;
    }

    /// Handles Enter, accepting an untouched default or submitting the buffer.
    #[must_use]
    pub fn enter(&mut self) -> EnterAction {
        if self.ghost_visible
            && self.accept_ghost
            && let Some(ghost) = self.ghost.clone()
        {
            self.buffer = ghost;
            self.ghost_visible = false;
            return EnterAction::Accepted;
        }
        EnterAction::Submit(self.buffer.clone())
    }

    /// Restores the buffer after a validation failure without reviving ghost
    /// text, so clearing the field remains an explicit empty submission.
    pub fn restore_after_error(&mut self, value: &str) {
        self.buffer = value.to_owned();
        self.ghost_visible = false;
    }

    /// Renders the prompt line, optionally applying ANSI styling.
    #[must_use]
    pub fn render(&self, ansi: bool) -> String {
        let mut line = format!("{} {}", PROMPT, self.label);
        if !self.buffer.is_empty() {
            line.push(' ');
            line.push_str(&self.buffer);
        } else if ansi {
            line.push(' ');
        }
        if !self.ghost_visible {
            return line;
        }
        let Some(ghost) = self.ghost.as_deref() else {
            return line;
        };
        let tag = if self.accept_ghost {
            TAG_DEFAULT
        } else {
            TAG_HINT
        };
        if ansi {
            if !self.buffer.is_empty() {
                line.push(' ');
            }
            line.push_str(&paint(Role::Ghost, ghost, true));
            line.push(' ');
            line.push_str(&paint(Role::Muted, tag, true));
        } else {
            let kind = if self.accept_ghost { "default" } else { "hint" };
            line.push_str(&format!(" [{kind}: {ghost}]"));
        }
        line
    }

    /// Renders the collapsed line shown after a valid submission.
    #[must_use]
    pub fn submitted(&self, value: &str, ansi: bool) -> String {
        let shown = if value.is_empty() { "(empty)" } else { value };
        let check = CHECK.to_string();
        let marker = if ansi {
            paint(Role::Ok, &check, true)
        } else {
            check
        };
        format!("{marker} {} \u{00B7} {shown}", self.label)
    }

    /// Returns the number of terminal columns occupied by visible ghost text.
    #[must_use]
    pub fn ghost_columns(&self) -> usize {
        if !self.ghost_visible {
            return 0;
        }
        let Some(ghost) = self.ghost.as_deref() else {
            return 0;
        };
        let tag = if self.accept_ghost {
            TAG_DEFAULT
        } else {
            TAG_HINT
        };
        ghost.chars().count() + 1 + tag.chars().count()
    }
}
