//! Redacted log snapshots and Server-Sent Events streaming.

use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{Query, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::stream::{self, Stream};
use hl_core::{DEFAULT_LOG_LINES, MAX_LOG_LINES};
use hl_log::{LogEntry, LogFilter, SearchMode, Severity, parse_log_line};
use serde::Deserialize;
use serde_json::{Value, json};

use super::redact::Redactor;
use super::{ApiError, WebState};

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

pub(super) async fn snapshot(
    State(state): State<Arc<WebState>>,
    Query(query): Query<LogQuery>,
) -> Result<Json<Value>, ApiError> {
    let filter = filter(&query)?;
    let redactor = Redactor::from_context(&state.context);
    let keep = query.lines.unwrap_or(DEFAULT_LOG_LINES).min(MAX_LOG_LINES);
    let mut entries = collect(&state, query.stack.as_deref(), &filter, &redactor);
    let start = entries.len().saturating_sub(keep);
    entries.drain(..start);
    Ok(Json(json!({ "lines": entries })))
}

pub(super) async fn stream(
    State(state): State<Arc<WebState>>,
    Query(query): Query<LogQuery>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ApiError> {
    let stack = query
        .stack
        .clone()
        .ok_or_else(|| ApiError::bad_request("streaming requires a stack name"))?;
    let filter = filter(&query)?;
    let redactor = Redactor::from_context(&state.context);
    let path = state
        .layout()
        .runtime_dir()
        .join("logs")
        .join(format!("{stack}.log"));
    let initial = State0 {
        path,
        offset: 0,
        stack,
        filter,
        redactor,
        pending: Vec::new(),
    };
    let stream = stream::unfold(initial, |mut current| async move {
        loop {
            if let Some(line) = current.pending.pop() {
                return Some((Ok(Event::default().data(line)), current));
            }
            let len = tokio::fs::metadata(&current.path)
                .await
                .map(|metadata| metadata.len() as usize)
                .unwrap_or(0);
            if len < current.offset {
                current.offset = 0;
            }
            // Skip the read while the log has not grown past the consumed offset.
            if len > current.offset {
                let text = tokio::fs::read_to_string(&current.path)
                    .await
                    .unwrap_or_default();
                if text.len() < current.offset {
                    current.offset = 0;
                }
                if let Some(slice) = complete_lines(&text, &mut current.offset) {
                    current.pending =
                        parse_block(&current.stack, slice, &current.filter, &current.redactor);
                }
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

/// Returns the newly appended complete lines and advances `offset` past them.
fn complete_lines<'a>(text: &'a str, offset: &mut usize) -> Option<&'a str> {
    let unread = text.get(*offset..)?;
    let last_newline = unread.rfind('\n')?;
    let end = *offset + last_newline + 1;
    let slice = &text[*offset..end];
    *offset = end;
    Some(slice)
}

struct State0 {
    path: PathBuf,
    offset: usize,
    stack: String,
    filter: LogFilter,
    redactor: Redactor,
    pending: Vec<String>,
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

fn collect(
    state: &WebState,
    stack: Option<&str>,
    filter: &LogFilter,
    redactor: &Redactor,
) -> Vec<Value> {
    let directory = state.layout().runtime_dir().join("logs");
    let stacks = match stack {
        Some(stack) => vec![stack.to_owned()],
        None => list_logs(&directory),
    };
    let mut entries = Vec::new();
    for name in stacks {
        let path = directory.join(format!("{name}.log"));
        let Ok(text) = std::fs::read_to_string(path) else {
            continue;
        };
        entries.extend(line_values(&name, &text, filter, redactor));
    }
    entries
}

fn list_logs(directory: &std::path::Path) -> Vec<String> {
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

fn line_values(stack: &str, text: &str, filter: &LogFilter, redactor: &Redactor) -> Vec<Value> {
    text.lines()
        .map(|line| parse_log_line(stack, line))
        .filter(|entry| filter.matches(entry))
        .map(|entry| value(&entry, redactor))
        .collect()
}

fn value(entry: &LogEntry, redactor: &Redactor) -> Value {
    json!({
        "timestamp": entry.timestamp,
        "stack": entry.stack,
        "container": entry.container,
        "severity": entry.severity.label(),
        "message": redactor.redact(&entry.message),
    })
}

fn parse_block(stack: &str, text: &str, filter: &LogFilter, redactor: &Redactor) -> Vec<String> {
    let mut lines: Vec<String> = text
        .lines()
        .map(|line| parse_log_line(stack, line))
        .filter(|entry| filter.matches(entry))
        .map(|entry| {
            format!(
                "{} [{}] {}",
                entry.timestamp.as_deref().unwrap_or("-"),
                entry.severity.label(),
                redactor.redact(&entry.message)
            )
        })
        .collect();
    lines.reverse();
    lines
}
