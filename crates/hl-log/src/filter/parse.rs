//! Raw output line parsing into stack-scoped log entries.

use crate::severity::Severity;

use super::LogEntry;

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

/// Phrases that mark an entry as an error even without a severity label.
const ERROR_PHRASES: [&str; 3] = ["is not defined", "fatal", "exception"];

fn detect_severity(content: &str) -> Option<Severity> {
    let labelled = content.split_whitespace().find_map(|token| {
        let trimmed = token
            .trim_matches(|c: char| matches!(c, '[' | ']' | '(' | ')' | ':' | ',' | '-' | '|'));
        Severity::parse(trimmed)
    });
    if labelled.is_some() {
        return labelled;
    }
    let lowered = content.to_lowercase();
    if ERROR_PHRASES.iter().any(|phrase| lowered.contains(phrase)) {
        return Some(Severity::Error);
    }
    None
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
