//! Control-plane event journal query endpoint with multi-facet filtering.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use hl_core::{DEFAULT_LOG_LINES, MAX_LOG_LINES};
use hl_log::Search;
use serde::Deserialize;
use serde_json::{Value, json};

use super::query::{parse_search_mode, validate_optional_stack};
use super::{ApiError, WebState};
use crate::audit::{AuditEvent, AuditKind};

/// Derived journal severity. The audit schema has no severity field, so the
/// level maps from the event kind and detail content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    Debug,
    Info,
    Warn,
    Error,
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct JournalQuery {
    stack: Option<String>,
    kind: Option<String>,
    level: Option<String>,
    since: Option<u64>,
    until: Option<u64>,
    pattern: Option<String>,
    mode: Option<String>,
    lines: Option<usize>,
}

pub(super) async fn list(
    State(state): State<Arc<WebState>>,
    Query(query): Query<JournalQuery>,
) -> Result<Json<Value>, ApiError> {
    let search = match &query.pattern {
        None => None,
        Some(pattern) => {
            let mode = parse_search_mode(query.mode.as_deref())?;
            Some(
                Search::new(pattern, mode)
                    .map_err(|error| ApiError::bad_request(error.to_string()))?,
            )
        }
    };
    validate_optional_stack(query.stack.as_deref())?;
    let minimum = parse_level(query.level.as_deref())?;

    let mut events: Vec<AuditEvent> = state
        .context
        .audit()
        .read_all()?
        .into_iter()
        .filter(|event| matches(event, &query, minimum, search.as_ref()))
        .collect();
    let keep = query.lines.unwrap_or(DEFAULT_LOG_LINES).min(MAX_LOG_LINES);
    let start = events.len().saturating_sub(keep);
    events.drain(..start);
    Ok(Json(json!({ "events": events })))
}

fn parse_level(raw: Option<&str>) -> Result<Option<Level>, ApiError> {
    let Some(raw) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
        return Ok(None);
    };
    match raw.to_ascii_lowercase().as_str() {
        "all" => Ok(None),
        "error" => Ok(Some(Level::Error)),
        "warn" | "warning" => Ok(Some(Level::Warn)),
        "info" | "log" | "info/log" => Ok(Some(Level::Info)),
        "debug" | "trace" => Ok(Some(Level::Debug)),
        _ => Err(ApiError::bad_request(format!(
            "unknown journal level '{raw}'"
        ))),
    }
}

fn matches(
    event: &AuditEvent,
    query: &JournalQuery,
    minimum: Option<Level>,
    search: Option<&Search>,
) -> bool {
    if let Some(stack) = &query.stack
        && event.stack.as_deref() != Some(stack.as_str())
    {
        return false;
    }
    if let Some(kind) = &query.kind
        && serde_json::from_value::<AuditKind>(Value::String(kind.clone())).ok() != Some(event.kind)
    {
        return false;
    }
    if minimum.is_some_and(|minimum| event_level(event) < minimum) {
        return false;
    }
    if query.since.is_some_and(|since| event.timestamp < since) {
        return false;
    }
    if query.until.is_some_and(|until| event.timestamp > until) {
        return false;
    }
    search.is_none_or(|search| search.matches(&event.detail))
}

fn event_level(event: &AuditEvent) -> Level {
    let detail = event.detail.to_ascii_lowercase();
    let has_error_word = [
        "error",
        "failed",
        "failure",
        "fatal",
        "panic",
        "denied",
        "unhealthy",
        "timeout",
        "timed out",
        "corrupt",
    ]
    .iter()
    .any(|word| detail.contains(word));
    if matches!(event.kind, AuditKind::AutoRollback) || has_error_word {
        return Level::Error;
    }
    let has_warn_word = ["warn", "retry", "skipped", "missing", "drift", "stale"]
        .iter()
        .any(|word| detail.contains(word));
    if matches!(
        event.kind,
        AuditKind::DriftRepair
            | AuditKind::Rollback
            | AuditKind::Restore
            | AuditKind::StackRemoved
            | AuditKind::SecretChanged
    ) || has_warn_word
    {
        return Level::Warn;
    }
    if detail.contains("debug") || detail.contains("trace") {
        return Level::Debug;
    }
    Level::Info
}
