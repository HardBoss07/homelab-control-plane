//! Shared log line shaping, redaction ordering, and display formatting.

use hl_log::{LogEntry, parse_log_line};

use super::super::redact::Redactor;

/// Maximum retained bytes for one log line in snapshots and streams.
pub(super) const MAX_LOG_LINE_BYTES: usize = 64 * 1024;

/// Redacts a full line before parsing it from its capped trailing bytes.
pub(super) fn parse_shaped_line(redactor: &Redactor, stack: &str, line: &str) -> LogEntry {
    let cleaned = line.strip_suffix('\r').unwrap_or(line);
    let redacted = redactor.redact(cleaned);
    parse_log_line(stack, tail_str(&redacted, MAX_LOG_LINE_BYTES))
}

/// Redacts a line before returning its trailing capped text.
pub(super) fn redact_tail(redactor: &Redactor, line: &str) -> String {
    let redacted = redactor.redact(line);
    tail_str(&redacted, MAX_LOG_LINE_BYTES).to_owned()
}

/// Redacts raw bytes before returning the trailing capped UTF-8 bytes.
pub(super) fn redact_tail_bytes(redactor: &Redactor, raw: &[u8]) -> Vec<u8> {
    let decoded = String::from_utf8_lossy(raw);
    redact_tail(redactor, &decoded).into_bytes()
}

/// Formats one entry for SSE output using the console snapshot line shape.
pub(super) fn format_line(entry: &LogEntry) -> String {
    let mut parts = vec![
        entry.timestamp.as_deref().unwrap_or("-"),
        entry.stack.as_str(),
    ];
    if let Some(container) = entry.container.as_deref() {
        parts.push(container);
    }
    parts.push(entry.severity.label());
    parts.push(entry.message.as_str());
    parts.join(" ")
}

fn tail_str(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut start = text.len() - max;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}
