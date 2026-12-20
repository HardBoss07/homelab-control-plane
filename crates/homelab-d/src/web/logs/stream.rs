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
use hl_log::{LogFilter, parse_log_line};

use super::super::redact::Redactor;
use super::super::{ApiError, WebState};
use super::{LogQuery, filter};

/// Maximum bytes read from the log file in one SSE poll tick.
const MAX_SSE_READ_BYTES: u64 = 64 * 1024;
/// Reused buffer capacity above which the buffer shrinks back to the read cap.
const SSE_BUFFER_SHRINK_THRESHOLD: usize = 128 * 1024;

pub(crate) async fn stream(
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
}

impl TailReader {
    /// Reads one bounded chunk and reports whether unread bytes likely remain.
    fn poll(mut self, path: &Path) -> (Self, String, bool) {
        let Ok(meta) = std::fs::metadata(path) else {
            return (self, String::new(), false);
        };
        let identity = (meta.dev(), meta.ino());
        let mut len = meta.len();
        if self.identity != Some(identity) || self.file.is_none() {
            let Ok(file) = File::open(path) else {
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
        }
        if len < self.offset {
            self.offset = 0;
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
        let (end, text) = complete_chunk(&self.buffer);
        if end == 0 {
            return (self, String::new(), false);
        }
        self.offset = self.offset.saturating_add(end as u64);
        let more = hit_cap || self.offset < len;
        (self, text, more)
    }
}

/// Returns the complete newline-terminated bytes to emit and advances by them.
///
/// A line longer than the read cap advances by its complete UTF-8 prefix so the
/// stream makes progress; only an incomplete trailing character stays unread.
/// Interior invalid bytes pass through for lossy decoding.
fn complete_chunk(bytes: &[u8]) -> (usize, String) {
    let end = match bytes.iter().rposition(|byte| *byte == b'\n') {
        Some(index) => index + 1,
        None if bytes.len() as u64 >= MAX_SSE_READ_BYTES => utf8_complete_prefix(bytes),
        None => 0,
    };
    if end == 0 {
        return (0, String::new());
    }
    (end, String::from_utf8_lossy(&bytes[..end]).into_owned())
}

/// Splits off only an incomplete 1 to 3 byte UTF-8 sequence at the buffer end.
///
/// A trailing suffix that fails decoding with no error length is an incomplete
/// sequence, so it is deferred to the next tick. Any other suffix, including an
/// interior invalid byte or a complete multi-byte character, is kept so the
/// buffer always advances even when it contains only invalid bytes.
fn utf8_complete_prefix(bytes: &[u8]) -> usize {
    let len = bytes.len();
    for trim in 1..=3.min(len) {
        let split = len - trim;
        match std::str::from_utf8(&bytes[split..]) {
            Ok(_) => return len,
            Err(error) if error.valid_up_to() == 0 && error.error_len().is_none() => return split,
            Err(_) => {}
        }
    }
    len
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
