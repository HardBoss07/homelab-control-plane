use std::io::IsTerminal;

use anyhow::{Context, Result};
use hl_core::terminal_config::{CONNECTOR, CROSS, Role, paint, rail_enabled, stdout_color_enabled};
use inquire::{Confirm, InquireError, MultiSelect, Password, Select, Text};
use zeroize::Zeroizing;

pub mod ghost;
mod terminal;
pub mod validators;

use ghost::GhostState;
use terminal::RenderStrings;

/// Validates a raw text answer before it is returned to the caller.
pub type Validator = fn(&str) -> Result<(), String>;

const HELP_SELECT: &str = "Up/Down to move, Enter to confirm";
const HELP_MULTI: &str = "Space to toggle, Enter to confirm";
const HELP_CONFIRM: &str = "y for yes, n for no";

/// Renders one rejection line with the shared cross marker and optional rail.
#[must_use]
pub fn rejection_line(message: &str) -> String {
    let color = stdout_color_enabled(false);
    let marker = format!("{} {message}", CROSS);
    let styled = paint(Role::Fail, &marker, color);
    let columns = std::env::var("COLUMNS")
        .ok()
        .and_then(|value| value.parse().ok())
        .or_else(terminal::terminal_columns);
    if color && rail_enabled(columns) {
        let rail = paint(Role::Rail, &CONNECTOR.to_string(), color);
        format!("{rail} {styled}")
    } else {
        styled
    }
}

/// Terminal-independent prompt surface so commands can be tested with scripted answers.
pub trait Prompt {
    /// Returns false when prompts cannot read from an interactive terminal.
    fn is_interactive(&self) -> bool {
        true
    }

    /// Asks for free text, optionally with a default shown as ghost text.
    fn text(&mut self, label: &str, default: Option<&str>) -> Result<String>;

    /// Asks for free text with an optional ghost hint or default and a
    /// validator. Invalid input is rejected before the value is returned.
    fn text_input(
        &mut self,
        label: &str,
        default: Option<&str>,
        hint: Option<&str>,
        validator: Option<Validator>,
    ) -> Result<String> {
        let _ = hint;
        loop {
            let value = self.text(label, default)?;
            let Some(check) = validator else {
                return Ok(value);
            };
            match check(&value) {
                Ok(()) => return Ok(value),
                Err(message) => self.reject(&message)?,
            }
        }
    }

    /// Asks for free text pre-filled with an editable initial value.
    ///
    /// Unlike `text`, submitting an emptied field returns an empty string, so
    /// callers can use blank input as an explicit opt-out.
    fn prefilled_text(&mut self, label: &str, initial: &str) -> Result<String>;

    /// Asks for a sensitive value that is never echoed.
    fn password(&mut self, label: &str) -> Result<Zeroizing<String>>;

    /// Asks the user to choose one option and returns its index.
    fn select(&mut self, label: &str, options: &[String]) -> Result<usize>;

    /// Asks the user to choose zero or more options and returns their indexes.
    fn multi_select(&mut self, label: &str, options: &[String]) -> Result<Vec<usize>>;

    /// Asks a yes/no question.
    fn confirm(&mut self, label: &str) -> Result<bool>;

    /// Asks a yes/no question with an explicit default answer.
    fn confirm_default(&mut self, label: &str, default: bool) -> Result<bool> {
        let _ = default;
        self.confirm(label)
    }

    /// Reports a validation or input rejection with the shared marker.
    fn reject(&mut self, message: &str) -> Result<()> {
        self.message(&rejection_line(message))
    }

    /// Shows informational output, such as a TOTP QR code.
    fn message(&mut self, text: &str) -> Result<()>;
}

/// Prompt implementation backed by `inquire` terminal widgets.
#[derive(Debug, Default)]
pub struct TerminalPrompt;

impl Prompt for TerminalPrompt {
    fn is_interactive(&self) -> bool {
        std::io::stdin().is_terminal()
    }

    fn text(&mut self, label: &str, default: Option<&str>) -> Result<String> {
        self.text_input(label, default, None, None)
    }

    fn text_input(
        &mut self,
        label: &str,
        default: Option<&str>,
        hint: Option<&str>,
        validator: Option<Validator>,
    ) -> Result<String> {
        let ghost = default.or(hint);
        let mut state = GhostState::new(label, ghost, default.is_some());
        if hl_core::terminal_config::ghost_terminal() {
            terminal::run_ghost(&mut state, validator)
        } else {
            terminal::run_plain(&mut state, validator)
        }
    }

    fn prefilled_text(&mut self, label: &str, initial: &str) -> Result<String> {
        let strings = RenderStrings::new();
        Text::new(label)
            .with_initial_value(initial)
            .with_render_config(strings.config())
            .with_help_message("Enter to accept, or edit the value")
            .prompt()
            .map_err(|error| prompt_error("read", label, error))
    }

    fn password(&mut self, label: &str) -> Result<Zeroizing<String>> {
        let strings = RenderStrings::new();
        let value = Password::new(label)
            .without_confirmation()
            .with_render_config(strings.config())
            .prompt()
            .map_err(|error| prompt_error("read", label, error))?;
        Ok(Zeroizing::new(value))
    }

    fn select(&mut self, label: &str, options: &[String]) -> Result<usize> {
        let strings = RenderStrings::new();
        let choice = Select::new(label, options.to_vec())
            .with_render_config(strings.config())
            .with_help_message(HELP_SELECT)
            .prompt()
            .map_err(|error| prompt_error("select", label, error))?;
        index_of(options, &choice)
    }

    fn multi_select(&mut self, label: &str, options: &[String]) -> Result<Vec<usize>> {
        let strings = RenderStrings::new();
        let choices = MultiSelect::new(label, options.to_vec())
            .with_render_config(strings.config())
            .with_help_message(HELP_MULTI)
            .prompt()
            .map_err(|error| prompt_error("select", label, error))?;
        choices
            .iter()
            .map(|choice| index_of(options, choice))
            .collect()
    }

    fn confirm(&mut self, label: &str) -> Result<bool> {
        let strings = RenderStrings::new();
        let display =
            if label.contains("(Y/n)") || label.contains("(y/N)") || label.contains("(y/n)") {
                label.to_owned()
            } else {
                format!("{label} (y/n)")
            };
        Confirm::new(&display)
            .with_render_config(strings.config())
            .with_help_message(HELP_CONFIRM)
            .prompt()
            .map_err(|error| prompt_error("confirm", label, error))
    }

    fn confirm_default(&mut self, label: &str, default: bool) -> Result<bool> {
        let strings = RenderStrings::new();
        Confirm::new(label)
            .with_default(default)
            .with_render_config(strings.config())
            .with_help_message(HELP_CONFIRM)
            .prompt()
            .map_err(|error| prompt_error("confirm", label, error))
    }

    fn message(&mut self, text: &str) -> Result<()> {
        println!("{text}");
        Ok(())
    }
}

fn index_of(options: &[String], choice: &str) -> Result<usize> {
    options
        .iter()
        .position(|option| option == choice)
        .with_context(|| format!("selection '{choice}' was not offered"))
}

fn prompt_error(verb: &str, label: &str, error: InquireError) -> anyhow::Error {
    match error {
        InquireError::OperationCanceled => anyhow::anyhow!(
            "prompt '{label}' was cancelled; no further changes were made; \
             re-run the command to continue"
        ),
        InquireError::OperationInterrupted => anyhow::anyhow!(
            "prompt '{label}' was interrupted (Ctrl+C); no further changes were made; \
             re-run the command to continue"
        ),
        other => anyhow::anyhow!("failed to {verb} {label}: {other}"),
    }
}
