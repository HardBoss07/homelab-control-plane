//! Rotation-safe SSE streaming of appended log lines.

use std::convert::Infallible;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Query, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::stream::{self, Stream};
use hl_core::open_no_follow;
use hl_log::{LogFilter, parse_log_line};

use super::super::redact::Redactor;
use super::super::{ApiError, WebState};
use super::{LogQuery, filter};
use crate::error::DaemonError;

/// Maximum bytes read from the log file in one SSE poll tick.
const MAX_SSE_READ_BYTES: u64 = 64 * 1024;
/// Reused buffer capacity above which the buffer shrinks back to the read cap.
const SSE_BUFFER_SHRINK_THRESHOLD: usize = 128 * 1024;
/// Largest newline-free run retained before it is dropped.
const MAX_SSE_LINE_BYTES: usize = 256 * 1024;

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
    let redactor = tokio::task::spawn_blocking(move || Redactor::from_context(&context))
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
    redactor: Redactor,
    pending: Vec<String>,
    tail: TailReader,
}

async fn poll_tick(current: &mut StreamState) -> bool {
    let path = current.path.clone();
    let tail = std::mem::take(&mut current.tail);
    let outcome = tokio::task::spawn_blocking(move || tail.poll(&path)).await;
    match outcome {
        Ok((tail, text, more)) => {
            current.tail = tail;
            if !text.is_empty() {
                current.pending =
                    parse_block(&current.stack, &text, &current.filter, &current.redactor);
            }
            more
        }
        Err(error) => {
            tracing::warn!(%error, "log tail worker failed");
            current.tail = TailReader::default();
            false
        }
    }
}

#[derive(Default)]
struct TailReader {
    file: Option<File>,
    identity: Option<(u64, u64)>,
    offset: u64,
    buffer: Vec<u8>,
    carry: Vec<u8>,
    overflowed: bool,
}

impl TailReader {
    /// Reads one bounded chunk and reports whether unread bytes likely remain.
    ///
    /// Only complete newline-terminated lines are returned. A newline-free run
    /// is carried across ticks up to `MAX_SSE_LINE_BYTES`, then dropped, so
    /// fragments of one logical line never bypass whole-line redaction.
    fn poll(mut self, path: &Path) -> (Self, String, bool) {
        let Ok(meta) = std::fs::metadata(path) else {
            return (self, String::new(), false);
        };
        let identity = (meta.dev(), meta.ino());
        let mut len = meta.len();
        if self.identity != Some(identity) || self.file.is_none() {
            let Ok(file) = open_no_follow(path) else {
                return (self, String::new(), false);
            };
            let Ok(opened) = file.metadata() else {
                return (self, String::new(), false);
            };
            self.identity = Some((opened.dev(), opened.ino()));
            len = opened.len();
            self.file = Some(file);
            self.offset = 0;
            self.buffer.clear();
            self.carry.clear();
            self.overflowed = false;
        }
        if len < self.offset {
            // The file was truncated or rotated underneath the reader.
            self.offset = 0;
            self.carry.clear();
            self.overflowed = false;
        }
        if len <= self.offset {
            return (self, String::new(), false);
        }
        let Some(file) = self.file.as_mut() else {
            return (self, String::new(), false);
        };
        if file.seek(SeekFrom::Start(self.offset)).is_err() {
            return (self, String::new(), false);
        }
        self.buffer.clear();
        let mut limited = (&*file).take(MAX_SSE_READ_BYTES);
        if limited.read_to_end(&mut self.buffer).is_err() {
            self.buffer.clear();
            return (self, String::new(), false);
        }
        let hit_cap = self.buffer.len() as u64 >= MAX_SSE_READ_BYTES;
        if self.buffer.capacity() > SSE_BUFFER_SHRINK_THRESHOLD {
            self.buffer.shrink_to(MAX_SSE_READ_BYTES as usize);
        }
        self.offset = self.offset.saturating_add(self.buffer.len() as u64);
        let mut output = String::new();
        let mut cursor = 0;
        if self.overflowed {
            match self.buffer.iter().position(|byte| *byte == b'\n') {
                Some(index) => {
                    // The oversized run ended; bytes after it start a new line.
                    self.overflowed = false;
                    cursor = index + 1;
                }
                None => {
                    let more = hit_cap || self.offset < len;
                    return (self, String::new(), more);
                }
            }
        }
        while cursor < self.buffer.len() {
            match self.buffer[cursor..].iter().position(|byte| *byte == b'\n') {
                Some(relative) => {
                    let end = cursor + relative;
                    // Count the newline byte at `end`: the emitted line is the
                    // carried fragment plus every buffered byte through `end`.
                    let line_len = self.carry.len() + (end - cursor) + 1;
                    if line_len > MAX_SSE_LINE_BYTES {
                        // Drop the whole oversized line and resume after its
                        // newline; the carry must not leak into the next line.
                        self.carry.clear();
                        cursor = end + 1;
                        continue;
                    }
                    let mut line = std::mem::take(&mut self.carry);
                    // The slice already ends with the newline byte.
                    line.extend_from_slice(&self.buffer[cursor..=end]);
                    output.push_str(&String::from_utf8_lossy(&line));
                    cursor = end + 1;
                }
                None => {
                    self.carry.extend_from_slice(&self.buffer[cursor..]);
                    break;
                }
            }
        }
        if self.carry.len() > MAX_SSE_LINE_BYTES {
            self.carry.clear();
            self.overflowed = true;
        }
        let more = hit_cap || self.offset < len;
        (self, output, more)
    }
}

fn parse_block(stack: &str, text: &str, filter: &LogFilter, redactor: &Redactor) -> Vec<String> {
    let mut lines: Vec<String> = text
        .lines()
        // Redact the whole line before parsing so container and timestamp
        // fields, which are derived from raw content, are masked too.
        .map(|line| parse_log_line(stack, &redactor.redact(line)))
        .filter(|entry| filter.matches(entry))
        .map(|entry| {
            format!(
                "{} [{}] {}",
                entry.timestamp.as_deref().unwrap_or("-"),
                entry.severity.label(),
                entry.message
            )
        })
        .collect();
    lines.reverse();
    lines
}
