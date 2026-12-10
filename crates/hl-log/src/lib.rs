//! Cross-stack log parsing, filtering, and deterministic terminal formatting.

pub mod error;
pub mod filter;

pub use error::{LogError, LogResult};
pub use filter::{
    LogEntry, LogFilter, Severity, color_code, format_entry, parse_log_line, validate_since,
};
