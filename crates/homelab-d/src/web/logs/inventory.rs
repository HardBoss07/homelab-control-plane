//! Runtime log inventory helpers shared by snapshot collection.

use std::path::Path;

use hl_log::LogEntry;
use serde_json::{Value, json};

/// Lists stack names that own a runtime `.log` file, sorted by name.
/// A missing or unreadable directory yields an empty list.
pub(super) fn list_logs(directory: &Path) -> Vec<String> {
    let Ok(read) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut stacks: Vec<String> = read
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            (path.extension().and_then(|ext| ext.to_str()) == Some("log"))
                .then(|| {
                    path.file_stem()
                        .and_then(|stem| stem.to_str())
                        .map(str::to_owned)
                })
                .flatten()
        })
        .collect();
    stacks.sort();
    stacks
}

/// Shapes one parsed entry into the console JSON line object.
pub(super) fn value(entry: &LogEntry) -> Value {
    json!({
        "timestamp": entry.timestamp,
        "stack": entry.stack,
        "container": entry.container,
        "severity": entry.severity.label(),
        "message": entry.message,
    })
}
