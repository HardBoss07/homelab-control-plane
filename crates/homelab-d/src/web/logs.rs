//! Redacted log snapshots and Server-Sent Events streaming.

mod inventory;
mod shape;
mod snapshot;
mod stream;

use axum::http::StatusCode;
use hl_log::{LogError, LogFilter, Severity};
use serde::Deserialize;

use super::ApiError;
use super::query::{parse_search_mode, validate_optional_stack};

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
    let severity = match query.level.as_deref() {
        Some(raw) => Severity::parse(raw)
            .ok_or_else(|| ApiError::bad_request(format!("unknown log level '{raw}'")))?,
        None => Severity::Info,
    };
    let mut filter = LogFilter::new(severity);
    validate_optional_stack(query.stack.as_deref())?;
    if let Some(stack) = &query.stack {
        filter.set_stacks([stack.clone()]);
    }
    if let Some(container) = &query.container {
        filter = filter.with_container(container);
    }
    if let Some(pattern) = &query.pattern {
        let mode = parse_search_mode(query.mode.as_deref())?;
        filter = filter
            .with_search(pattern, mode)
            .map_err(|error| search_error(&error))?;
    }
    filter = filter
        .with_window(query.since.as_deref(), query.until.as_deref())
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    Ok(filter)
}

/// Maps a search build failure into the structured console error schema.
/// An invalid regex names the `pattern` field and its own stable code so
/// the console can point at substring mode as the safe fix; every other
/// log error keeps the plain bad-request mapping.
fn search_error(error: &LogError) -> ApiError {
    match error {
        LogError::InvalidPattern(_) => ApiError::structured(
            StatusCode::BAD_REQUEST,
            "invalid_regex",
            Some("pattern"),
            error.to_string(),
        ),
        other => ApiError::bad_request(other.to_string()),
    }
}
