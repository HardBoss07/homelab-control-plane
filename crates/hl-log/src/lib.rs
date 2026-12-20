//! Cross-stack log parsing, filtering, and deterministic terminal formatting.

use std::path::PathBuf;

use hl_core::PathLayout;

pub mod error;
pub mod filter;
pub mod search;
pub mod severity;
pub mod stream;

pub use error::{LogError, LogResult};
pub use filter::{LogEntry, LogFilter, color_code, format_entry, parse_log_line, validate_since};
pub use search::{Search, SearchMode, validate_window};
pub use severity::Severity;
pub use stream::{STDERR_TAIL_LIMIT, stream_command, stream_follow};

/// Returns the runtime `.env` file for a stack only while it still exists.
#[must_use]
pub fn existing_runtime_env(layout: &PathLayout, stack: &str) -> Option<PathBuf> {
    let path = layout.stack_env_file(stack);
    path.is_file().then_some(path)
}
