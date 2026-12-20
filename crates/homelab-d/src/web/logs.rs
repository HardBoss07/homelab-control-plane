//! Redacted log snapshots and Server-Sent Events streaming.

mod snapshot;
mod stream;

use hl_log::{LogFilter, SearchMode, Severity};
use serde::Deserialize;

use super::ApiError;

pub(super) use snapshot::snapshot;
pub(super) use stream::stream;

/// Log display filter shared by snapshots and streams.
#[derive(Debug, Deserialize, Default)]
pub(super) struct LogQuery {
    stack: Option<String>,
    container: Option<String>,
    level: Option<String>,
    pattern: Option<String>,
    mode: Option<String>,
    since: Option<String>,
    until: Option<String>,
    lines: Option<usize>,
}

fn filter(query: &LogQuery) -> Result<LogFilter, ApiError> {
    let severity = query
        .level
        .as_deref()
        .and_then(Severity::parse)
        .unwrap_or(Severity::Info);
    let mut filter = LogFilter::new(severity);
    if let Some(stack) = &query.stack {
        if !hl_core::is_valid_stack_name(stack) {
            return Err(ApiError::bad_request(format!(
                "invalid stack name '{stack}'"
            )));
        }
        filter.set_stacks([stack.clone()]);
    }
    if let Some(container) = &query.container {
        filter = filter.with_container(container);
    }
    if let Some(pattern) = &query.pattern {
        let mode = query
            .mode
            .as_deref()
            .map(|raw| {
                SearchMode::parse(raw)
                    .ok_or_else(|| ApiError::bad_request(format!("unknown search mode '{raw}'")))
            })
            .transpose()?
            .unwrap_or(SearchMode::Regex);
        filter = filter
            .with_search(pattern, mode)
            .map_err(|error| ApiError::bad_request(error.to_string()))?;
    }
    filter = filter
        .with_window(query.since.as_deref(), query.until.as_deref())
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    Ok(filter)
}
