use hl_core::{MAX_LOG_SEARCH_LEN, MAX_LOG_WINDOW_LEN, MIN_LOG_WINDOW_LEN};
use regex::Regex;

use crate::error::{LogError, LogResult};

/// Search behavior for a log or journal pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SearchMode {
    /// Case-insensitive literal substring match.
    #[default]
    Substring,
    /// Compiled regular expression match.
    Regex,
}

impl SearchMode {
    /// Parses `substring` or `regex`, defaulting to substring for unknown input.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "substring" | "literal" | "text" => Some(Self::Substring),
            "regex" | "re" => Some(Self::Regex),
            _ => None,
        }
    }
}

/// Bounded, precompiled search pattern.
#[derive(Debug, Clone)]
pub enum Search {
    Substring(String),
    Regex(Regex),
}

impl Search {
    /// Builds a bounded pattern, rejecting oversized or invalid input.
    pub fn new(pattern: &str, mode: SearchMode) -> LogResult<Self> {
        if pattern.len() > MAX_LOG_SEARCH_LEN {
            return Err(LogError::PatternTooLong(MAX_LOG_SEARCH_LEN));
        }
        match mode {
            SearchMode::Substring => Ok(Self::Substring(pattern.to_lowercase())),
            SearchMode::Regex => Ok(Self::Regex(Regex::new(pattern)?)),
        }
    }

    /// Returns true when the message matches this pattern.
    #[must_use]
    pub fn matches(&self, message: &str) -> bool {
        match self {
            Self::Substring(needle) => message.to_lowercase().contains(needle),
            Self::Regex(pattern) => pattern.is_match(message),
        }
    }
}

/// Validates a bounded ISO 8601 style time window value.
pub fn validate_window(value: &str) -> LogResult<()> {
    let trimmed = value.trim();
    let valid = (MIN_LOG_WINDOW_LEN..=MAX_LOG_WINDOW_LEN).contains(&trimmed.len())
        && trimmed
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '-' | ':' | 'T' | '.' | 'Z' | '+'));
    if valid {
        Ok(())
    } else {
        Err(LogError::InvalidWindow(value.to_owned()))
    }
}
