//! Control-plane event journal query endpoint with multi-facet filtering.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use hl_core::{DEFAULT_LOG_LINES, MAX_LOG_LINES};
use hl_log::{Search, SearchMode};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, WebState};
use crate::audit::{AuditEvent, AuditKind};

#[derive(Debug, Deserialize, Default)]
pub(super) struct JournalQuery {
    stack: Option<String>,
    kind: Option<String>,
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
            let mode = match &query.mode {
                None => SearchMode::Regex,
                Some(raw) => SearchMode::parse(raw)
                    .ok_or_else(|| ApiError::bad_request(format!("unknown search mode '{raw}'")))?,
            };
            Some(
                Search::new(pattern, mode)
                    .map_err(|error| ApiError::bad_request(error.to_string()))?,
            )
        }
    };
    if query
        .stack
        .as_deref()
        .is_some_and(|stack| !hl_core::is_valid_stack_name(stack))
    {
        return Err(ApiError::bad_request("invalid stack name"));
    }

    let mut events: Vec<AuditEvent> = state
        .context
        .audit()
        .read_all()?
        .into_iter()
        .filter(|event| matches(event, &query, search.as_ref()))
        .collect();
    let keep = query.lines.unwrap_or(DEFAULT_LOG_LINES).min(MAX_LOG_LINES);
    let start = events.len().saturating_sub(keep);
    events.drain(..start);
    Ok(Json(json!({ "events": events })))
}

fn matches(event: &AuditEvent, query: &JournalQuery, search: Option<&Search>) -> bool {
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
    if query.since.is_some_and(|since| event.timestamp < since) {
        return false;
    }
    if query.until.is_some_and(|until| event.timestamp > until) {
        return false;
    }
    search.is_none_or(|search| search.matches(&event.detail))
}
