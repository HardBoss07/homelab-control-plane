//! Cross-stack log parsing, filtering, and deterministic terminal formatting.

pub mod error;
pub mod filter;
pub mod search;
pub mod severity;

pub use error::{LogError, LogResult};
pub use filter::{LogEntry, LogFilter, color_code, format_entry, parse_log_line, validate_since};
pub use search::{Search, SearchMode, validate_window};
pub use severity::Severity;
