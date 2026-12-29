use std::collections::BTreeSet;

use hl_core::terminal_config::{RESET, TIMESTAMP_COLOR, sgr_code, stack_palette};
use hl_core::{SEVERITY_COLUMN_WIDTH, STACK_COLUMN_WIDTH, fnv1a_64};

use crate::error::{LogError, LogResult};
use crate::search::{Search, SearchMode, validate_window};
pub use crate::severity::Severity;

mod parse;
pub use parse::parse_log_line;
mod sort;
pub use sort::sort_entries;

/// One parsed log line scoped to a stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub stack: String,
    pub container: Option<String>,
    pub timestamp: Option<String>,
    pub severity: Severity,
    pub message: String,
}

/// Severity, stack, container, time window, and search filter for log entries.
#[derive(Debug, Clone)]
pub struct LogFilter {
    min_severity: Severity,
    search: Option<Search>,
    stacks: BTreeSet<String>,
    container: Option<String>,
    since: Option<String>,
    until: Option<String>,
}

impl LogFilter {
    /// Creates a filter that keeps entries at or above `min_severity`.
    #[must_use]
    pub fn new(min_severity: Severity) -> Self {
        Self {
            min_severity,
            search: None,
            stacks: BTreeSet::new(),
            container: None,
            since: None,
            until: None,
        }
    }

    /// Adds a case-sensitive regular expression matched against the message.
    pub fn with_pattern(mut self, pattern: &str) -> LogResult<Self> {
        self.search = Some(Search::new(pattern, SearchMode::Regex)?);
        Ok(self)
    }

    /// Adds a bounded substring or regex search over the message.
    pub fn with_search(mut self, pattern: &str, mode: SearchMode) -> LogResult<Self> {
        self.search = Some(Search::new(pattern, mode)?);
        Ok(self)
    }

    /// Restricts results to the given stacks. An empty set matches every stack.
    pub fn set_stacks(&mut self, stacks: impl IntoIterator<Item = String>) {
        self.stacks = stacks.into_iter().collect();
    }

    /// Restricts results to a container or service name, case-insensitively.
    pub fn with_container(mut self, container: &str) -> Self {
        let trimmed = container.trim();
        self.container = (!trimmed.is_empty()).then(|| trimmed.to_lowercase());
        self
    }

    /// Restricts results to entries whose timestamp falls inside the window.
    pub fn with_window(mut self, since: Option<&str>, until: Option<&str>) -> LogResult<Self> {
        if let Some(since) = since {
            validate_window(since)?;
            self.since = Some(since.trim().to_owned());
        }
        if let Some(until) = until {
            validate_window(until)?;
            self.until = Some(until.trim().to_owned());
        }
        Ok(self)
    }

    /// Returns true when the entry passes every configured filter.
    #[must_use]
    pub fn matches(&self, entry: &LogEntry) -> bool {
        if entry.severity < self.min_severity {
            return false;
        }
        if !self.stacks.is_empty() && !self.stacks.contains(&entry.stack) {
            return false;
        }
        if let Some(container) = &self.container {
            let matches = entry
                .container
                .as_deref()
                .is_some_and(|found| found.to_lowercase().contains(container));
            if !matches {
                return false;
            }
        }
        if (self.since.is_some() || self.until.is_some()) && !self.timestamp_in_window(entry) {
            return false;
        }
        match &self.search {
            Some(search) => search.matches(&entry.message),
            None => true,
        }
    }

    fn timestamp_in_window(&self, entry: &LogEntry) -> bool {
        let Some(timestamp) = entry.timestamp.as_deref() else {
            return false;
        };
        let after = self.since.as_deref().is_none_or(|since| timestamp >= since);
        let before = self.until.as_deref().is_none_or(|until| timestamp <= until);
        after && before
    }

    /// Returns the subset of entries accepted by this filter.
    #[must_use]
    pub fn apply<'a>(&self, entries: &'a [LogEntry]) -> Vec<&'a LogEntry> {
        entries.iter().filter(|entry| self.matches(entry)).collect()
    }
}

/// Returns a deterministic ANSI color code for a stack name.
#[must_use]
pub fn color_code(stack: &str) -> u8 {
    let hash = fnv1a_64(stack.as_bytes());
    stack_palette(hash as usize)
}

/// Width of the container column in formatted log output.
const CONTAINER_COLUMN_WIDTH: usize = 16;

/// Formats one entry as a single terminal line with optional ANSI colors.
#[must_use]
pub fn format_entry(entry: &LogEntry, color: bool) -> String {
    let timestamp = entry.timestamp.as_deref().unwrap_or("-");
    let container = entry.container.as_deref().unwrap_or("-");
    if !color {
        return format!(
            "{timestamp} {stack:<stack_width$} {container:<container_width$} {severity:<severity_width$} {message}",
            stack = entry.stack,
            stack_width = STACK_COLUMN_WIDTH,
            container = container,
            container_width = CONTAINER_COLUMN_WIDTH,
            severity = entry.severity.label(),
            severity_width = SEVERITY_COLUMN_WIDTH,
            message = entry.message
        );
    }
    let ts_sgr = sgr_code(TIMESTAMP_COLOR);
    let stack_sgr = sgr_code(color_code(&entry.stack));
    let sev_sgr = sgr_code(entry.severity.color_code());
    format!(
        "{ts_sgr}{timestamp}{RESET} {stack_sgr}{stack:<stack_width$}{RESET} \
         {container:<container_width$} \
         {sev_sgr}{severity:<severity_width$}{RESET} {message}",
        stack = entry.stack,
        stack_width = STACK_COLUMN_WIDTH,
        container = container,
        container_width = CONTAINER_COLUMN_WIDTH,
        severity = entry.severity.label(),
        severity_width = SEVERITY_COLUMN_WIDTH,
        message = entry.message
    )
}

/// Validates a `--since` window before it is forwarded to Docker Compose.
pub fn validate_since(value: &str) -> LogResult<()> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(LogError::InvalidSince(value.to_owned()));
    }

    let split = trimmed
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(trimmed.len());
    let (digits, remainder) = trimmed.split_at(split);
    let duration_ok = !digits.is_empty()
        && remainder.len() == 1
        && matches!(remainder, "s" | "m" | "h" | "d" | "w");
    let timestamp_ok = trimmed.len() >= 10 && trimmed.contains('-') && trimmed.contains(':');

    if duration_ok || timestamp_ok {
        Ok(())
    } else {
        Err(LogError::InvalidSince(value.to_owned()))
    }
}
