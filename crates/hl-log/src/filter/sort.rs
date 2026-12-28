//! Stable chronological ordering for interleaved log entries.

use std::cmp::Ordering;

use super::LogEntry;

/// Stably sorts entries by timestamp so lines from interleaved containers
/// read in time order. Entries without a timestamp sort first and keep
/// their arrival order.
pub fn sort_entries(entries: &mut [LogEntry]) {
    entries.sort_by(|a, b| match (&a.timestamp, &b.timestamp) {
        (Some(left), Some(right)) => left.cmp(right),
        (Some(_), None) => Ordering::Greater,
        (None, Some(_)) => Ordering::Less,
        (None, None) => Ordering::Equal,
    });
}
