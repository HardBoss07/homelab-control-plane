use std::io::IsTerminal;

use anyhow::{Context, Result};
use inquire::{Confirm, MultiSelect, Password, Select, Text};
use zeroize::Zeroizing;

/// Terminal-independent prompt surface so commands can be tested with scripted answers.
pub trait Prompt {
    /// Returns false when prompts cannot read from an interactive terminal.
    fn is_interactive(&self) -> bool {
        true
    }

    /// Asks for free text, optionally pre-filled with a default.
    fn text(&mut self, label: &str, default: Option<&str>) -> Result<String>;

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
        let mut prompt = Text::new(label);
        if let Some(default) = default {
            prompt = prompt.with_default(default);
        }
        prompt
            .prompt()
            .with_context(|| format!("failed to read {label}"))
    }

    fn password(&mut self, label: &str) -> Result<Zeroizing<String>> {
        let value = Password::new(label)
            .without_confirmation()
            .prompt()
            .with_context(|| format!("failed to read {label}"))?;
        Ok(Zeroizing::new(value))
    }

    fn select(&mut self, label: &str, options: &[String]) -> Result<usize> {
        let choice = Select::new(label, options.to_vec())
            .prompt()
            .with_context(|| format!("failed to select {label}"))?;
        index_of(options, &choice)
    }

    fn multi_select(&mut self, label: &str, options: &[String]) -> Result<Vec<usize>> {
        let choices = MultiSelect::new(label, options.to_vec())
            .prompt()
            .with_context(|| format!("failed to select {label}"))?;
        choices
            .iter()
            .map(|choice| index_of(options, choice))
            .collect()
    }

    fn confirm(&mut self, label: &str) -> Result<bool> {
        Confirm::new(label)
            .prompt()
            .with_context(|| format!("failed to confirm {label}"))
    }

    fn confirm_default(&mut self, label: &str, default: bool) -> Result<bool> {
        Confirm::new(label)
            .with_default(default)
            .prompt()
            .with_context(|| format!("failed to confirm {label}"))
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
