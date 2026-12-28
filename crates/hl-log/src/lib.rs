//! Cross-stack log parsing, filtering, and deterministic terminal formatting.

use std::path::PathBuf;

use hl_core::PathLayout;

pub mod error;
pub mod filter;
pub mod search;
pub mod severity;
pub mod stream;

pub use error::{LogError, LogResult};
pub use filter::{
    LogEntry, LogFilter, color_code, format_entry, parse_log_line, sort_entries, validate_since,
};
pub use search::{Search, SearchMode, validate_window};
pub use severity::Severity;
pub use stream::{STDERR_TAIL_LIMIT, stream_command, stream_follow};

/// Returns one materialized runtime `.env` file for a stack while it exists.
///
/// Service-scoped files live under `<runtime-env>/<stack>/<service>.env`. The
/// helper returns the first sorted service file, or a legacy shared file as a
/// fallback for upgrades that still have one in flight.
#[must_use]
pub fn existing_runtime_env(layout: &PathLayout, stack: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(entries) = std::fs::read_dir(layout.stack_env_dir(stack)) {
        for entry in entries.flatten() {
            let path = entry.path();
            let is_regular_file = entry.file_type().is_ok_and(|kind| kind.is_file());
            if is_regular_file && path.extension().and_then(|ext| ext.to_str()) == Some("env") {
                candidates.push(path);
            }
        }
    }
    candidates.sort();
    if let Some(path) = candidates.into_iter().next() {
        return Some(path);
    }
    let legacy = layout.stack_env_file(stack);
    legacy.is_file().then_some(legacy)
}
