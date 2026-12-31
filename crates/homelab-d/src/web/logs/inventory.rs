//! Runtime log inventory helpers shared by snapshot collection.

use std::path::Path;

use hl_log::LogEntry;
use serde_json::{Value, json};

/// Lists stack names for the console log inventory, sorted and deduplicated.
/// The result contains every stack configured in the manifest plus every
/// stack that already owns a runtime `.log` file, so a newly configured
/// stack stays visible in the dropdown before its first log line exists.
/// A missing or unreadable directory still yields the configured stacks.
pub(super) fn list_logs(directory: &Path, configured: &[String]) -> Vec<String> {
    let mut stacks: Vec<String> = configured.to_vec();
    if let Ok(read) = std::fs::read_dir(directory) {
        stacks.extend(
            read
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
                }),
        );
    }
    stacks.sort();
    stacks.dedup();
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
