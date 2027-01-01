//! Tail-first log snapshot collection with bounded memory and cross-stack merge.

mod scan;

use std::path::Path;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use hl_core::{DEFAULT_LOG_LINES, MAX_LOG_LINES};
use hl_log::{LogEntry, LogFilter};
use serde_json::{Value, json};

use self::scan::tail_lines;
use super::super::redact::Redactor;
use super::super::{ApiError, WebState};
use super::inventory::{list_logs, value};
use super::{LogQuery, filter};
use crate::error::DaemonError;

pub(crate) async fn snapshot(
    State(state): State<Arc<WebState>>,
    Query(query): Query<LogQuery>,
) -> Result<Json<Value>, ApiError> {
    let log_filter = filter(&query)?;
    let keep = query.lines.unwrap_or(DEFAULT_LOG_LINES).min(MAX_LOG_LINES);
    let directory = state.layout().runtime_dir().join("logs");
    let stack = query.stack;
    // Configured stacks stay in the inventory even before their first `.log`
    // file exists, so the console dropdown shows newly added stacks.
    let configured: Vec<String> = state
        .context
        .manifest_snapshot()
        .await
        .stacks
        .keys()
        .cloned()
        .collect();
    // Vault reads and decryption stay off the async executor.
    let context = state.context.clone();
    let (entries, stacks, truncated) = tokio::task::spawn_blocking(move || {
        let redactor = Redactor::from_context(&context);
        let (entries, truncated) = collect(
            &directory,
            stack.as_deref(),
            &log_filter,
            &redactor,
            keep,
            &configured,
        );
        (entries, list_logs(&directory, &configured), truncated)
    })
    .await
    .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?;
    Ok(Json(json!({
        "lines": entries,
        "stacks": stacks,
        "truncated": truncated,
    })))
}

fn collect(
    directory: &Path,
    stack: Option<&str>,
    filter: &LogFilter,
    redactor: &Redactor,
    keep: usize,
    configured: &[String],
) -> (Vec<Value>, bool) {
    if keep == 0 {
        return (Vec::new(), false);
    }
    let sources = match stack {
        Some(stack) => vec![stack.to_owned()],
        None => list_logs(directory, configured),
    };
    let mut candidates: Vec<LogEntry> = Vec::new();
    let mut discarded = false;
    for name in sources {
        let path = directory.join(format!("{name}.log"));
        let (mut entries, truncated) = tail_lines(&path, &name, filter, redactor, keep);
        discarded |= truncated;
        candidates.append(&mut entries);
    }
    // Sources are sorted by name and each stack yields oldest-first entries,
    // so a stable timestamp sort gives a deterministic tie-breaker across
    // stacks while preserving per-stack order for equal timestamps.
    candidates.sort_by(|left, right| match (&left.timestamp, &right.timestamp) {
        (Some(left), Some(right)) => left.cmp(right),
        (Some(_), None) => std::cmp::Ordering::Greater,
        (None, Some(_)) => std::cmp::Ordering::Less,
        (None, None) => std::cmp::Ordering::Equal,
    });
    let truncated = discarded || candidates.len() > keep;
    if candidates.len() > keep {
        let excess = candidates.len() - keep;
        candidates.drain(..excess);
    }
    (candidates.iter().map(value).collect(), truncated)
}
