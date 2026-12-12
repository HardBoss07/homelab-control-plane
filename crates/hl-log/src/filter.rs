use std::collections::BTreeSet;

use hl_core::{SEVERITY_COLUMN_WIDTH, STACK_COLUMN_WIDTH};

use crate::error::{LogError, LogResult};
use crate::search::{Search, SearchMode, validate_window};
pub use crate::severity::Severity;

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

/// Parses one raw output line into a stack-scoped entry.
#[must_use]
pub fn parse_log_line(stack: &str, line: &str) -> LogEntry {
    let cleaned = strip_ansi(line);
    let (container, content) = match cleaned.split_once(" | ") {
        Some((prefix, rest)) => {
            let prefix = prefix.trim();
            let container = (!prefix.is_empty()).then(|| prefix.to_owned());
            (container, rest.trim())
        }
        None => (None, cleaned.trim()),
    };
    let (timestamp, remainder) = split_timestamp(content);
    let severity = detect_severity(remainder).unwrap_or(Severity::Info);
    LogEntry {
        stack: stack.to_owned(),
        container,
        timestamp,
        severity,
        message: remainder.trim().to_owned(),
    }
}

fn split_timestamp(content: &str) -> (Option<String>, &str) {
    let mut parts = content.splitn(2, char::is_whitespace);
    let Some(first) = parts.next() else {
        return (None, content);
    };
    let looks_like_time = first.starts_with(|c: char| c.is_ascii_digit())
        && (first.contains(':') || first.contains('T'));
    if !looks_like_time {
        return (None, content);
    }
    let rest = parts.next().unwrap_or("");
    (Some(first.to_owned()), rest)
}

fn detect_severity(content: &str) -> Option<Severity> {
    content.split_whitespace().find_map(|token| {
        let trimmed = token
            .trim_matches(|c: char| matches!(c, '[' | ']' | '(' | ')' | ':' | ',' | '-' | '|'));
        Severity::parse(trimmed)
    })
}

fn strip_ansi(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    let mut characters = input.chars();
    while let Some(character) = characters.next() {
        if character == '\u{1b}' {
            if characters.next() == Some('[') {
                for next in characters.by_ref() {
                    if next.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
        } else {
            output.push(character);
        }
    }
    output
}

/// Returns a deterministic ANSI color code for a stack name.
#[must_use]
pub fn color_code(stack: &str) -> u8 {
    const PALETTE: [u8; 12] = [31, 32, 33, 34, 35, 36, 91, 92, 93, 94, 95, 96];
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in stack.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let index = (hash % PALETTE.len() as u64) as usize;
    PALETTE[index]
}

/// Formats one entry as a single terminal line with optional ANSI colors.
#[must_use]
pub fn format_entry(entry: &LogEntry, color: bool) -> String {
    let timestamp = entry.timestamp.as_deref().unwrap_or("-");
    if !color {
        return format!(
            "{timestamp} {stack:<stack_width$} {severity:<severity_width$} {message}",
            stack = entry.stack,
            stack_width = STACK_COLUMN_WIDTH,
            severity = entry.severity.label(),
            severity_width = SEVERITY_COLUMN_WIDTH,
            message = entry.message
        );
    }
    format!(
        "\x1b[90m{timestamp}\x1b[0m \x1b[{color}m{stack:<stack_width$}\x1b[0m \
         \x1b[{severity_color}m{severity:<severity_width$}\x1b[0m {message}",
        color = color_code(&entry.stack),
        stack = entry.stack,
        stack_width = STACK_COLUMN_WIDTH,
        severity_color = entry.severity.color_code(),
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
