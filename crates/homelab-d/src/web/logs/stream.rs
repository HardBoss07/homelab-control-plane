//! Rotation-safe SSE streaming of appended log lines.

use std::convert::Infallible;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::stream::{self, Stream};
use hl_log::{LogFilter, parse_log_line};

use self::tail::TailReader;
use super::super::redact::RedactorCache;
use super::super::{ApiError, WebState};
use super::shape::format_line;
use super::{LogQuery, filter};
use crate::context::DaemonContext;
use crate::error::DaemonError;

mod tail;

pub(crate) async fn stream(
    State(state): State<Arc<WebState>>,
    Query(query): Query<LogQuery>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ApiError> {
    let stack = query
        .stack
        .clone()
        .ok_or_else(|| ApiError::bad_request("streaming requires a stack name"))?;
    let filter = filter(&query)?;
    // Build the redactor once per stream, off the async executor, so every
    // request does not re-read and re-decrypt the vault on the handler thread.
    let context = state.context.clone();
    let initial_redactor = context.clone();
    let redactor = tokio::task::spawn_blocking(move || RedactorCache::new(&initial_redactor))
        .await
        .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?;
    let path = state
        .layout()
        .runtime_dir()
        .join("logs")
        .join(format!("{stack}.log"));
    let initial = StreamState {
        path,
        stack,
        filter,
        context,
        redactor,
        pending: Vec::new(),
        tail: TailReader::default(),
    };
    let stream = stream::unfold(initial, |mut current| async move {
        loop {
            if let Some(line) = current.pending.pop() {
                return Some((Ok(Event::default().data(line)), current));
            }
            let more = poll_tick(&mut current).await;
            if current.pending.is_empty() {
                if more {
                    // The last read filled the cap or left unread bytes, so poll
                    // again immediately while yielding to keep one noisy stream
                    // from starving other tasks.
                    tokio::task::yield_now().await;
                } else {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

struct StreamState {
    path: PathBuf,
    stack: String,
    filter: LogFilter,
    context: Arc<DaemonContext>,
    redactor: RedactorCache,
    pending: Vec<String>,
    tail: TailReader,
}

async fn poll_tick(current: &mut StreamState) -> bool {
    let path = current.path.clone();
    let context = current.context.clone();
    let tail = std::mem::take(&mut current.tail);
    let mut cache = std::mem::take(&mut current.redactor);
    let outcome = tokio::task::spawn_blocking(move || {
        cache.refresh(&context);
        let polled = tail.poll(&path, cache.redactor());
        (cache, polled)
    })
    .await;
    match outcome {
        Ok((cache, (tail, Ok((text, more))))) => {
            current.redactor = cache;
            current.tail = tail;
            if !text.is_empty() {
                current.pending = parse_block(&current.stack, &text, &current.filter);
            }
            more
        }
        Ok((cache, (tail, Err(error)))) => {
            current.redactor = cache;
            current.tail = tail;
            tracing::warn!(%error, path = %current.path.display(), "log tail poll failed");
            false
        }
        Err(error) => {
            tracing::warn!(%error, "log tail worker failed");
            current.tail = TailReader::default();
            false
        }
    }
}

fn parse_block(stack: &str, text: &str, filter: &LogFilter) -> Vec<String> {
    let mut lines: Vec<String> = text
        .lines()
        .map(|line| parse_log_line(stack, line))
        .filter(|entry| filter.matches(entry))
        .map(|entry| format_line(&entry))
        .collect();
    lines.reverse();
    lines
}
