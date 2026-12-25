//! Tail-first log snapshot collection with bounded memory.

use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use hl_core::{DEFAULT_LOG_LINES, MAX_LOG_LINES, open_no_follow};
use hl_log::{LogFilter, parse_log_line};
use serde_json::{Value, json};

use super::super::redact::Redactor;
use super::super::{ApiError, WebState};
use super::inventory::{list_logs, value};
use super::{LogQuery, filter};
use crate::error::DaemonError;

/// Bytes read from the end of a log file per tail-first snapshot chunk.
const SNAPSHOT_CHUNK_BYTES: u64 = 64 * 1024;
/// Maximum bytes retained for one newline-free line during backward scanning.
const MAX_SNAPSHOT_LINE_BYTES: usize = 64 * 1024;

pub(crate) async fn snapshot(
    State(state): State<Arc<WebState>>,
    Query(query): Query<LogQuery>,
) -> Result<Json<Value>, ApiError> {
    let log_filter = filter(&query)?;
    let keep = query.lines.unwrap_or(DEFAULT_LOG_LINES).min(MAX_LOG_LINES);
    let directory = state.layout().runtime_dir().join("logs");
    let stack = query.stack;
    // Vault reads and decryption stay off the async executor.
    let context = state.context.clone();
    let (entries, stacks, truncated) = tokio::task::spawn_blocking(move || {
        let redactor = Redactor::from_context(&context);
        let (entries, truncated) =
            collect(&directory, stack.as_deref(), &log_filter, &redactor, keep);
        (entries, list_logs(&directory), truncated)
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
) -> (Vec<Value>, bool) {
    if keep == 0 {
        return (Vec::new(), false);
    }
    let sources = match stack {
        Some(stack) => vec![stack.to_owned()],
        None => {
            let mut sources = list_logs(directory);
            sources.reverse();
            sources
        }
    };
    let mut entries = VecDeque::with_capacity(keep);
    let mut truncated = false;
    for name in sources {
        if truncated {
            break;
        }
        let path = directory.join(format!("{name}.log"));
        tail_lines(
            &path,
            &name,
            filter,
            redactor,
            keep,
            &mut entries,
            &mut truncated,
        );
    }
    (entries.into_iter().collect(), truncated)
}

struct Scanner<'a> {
    combined: Vec<u8>,
    carry: Vec<u8>,
    discarding_oversized: bool,
    stack: &'a str,
    filter: &'a LogFilter,
    redactor: &'a Redactor,
    keep: usize,
}

fn tail_lines(
    path: &Path,
    stack: &str,
    filter: &LogFilter,
    redactor: &Redactor,
    keep: usize,
    entries: &mut VecDeque<Value>,
    truncated: &mut bool,
) {
    let Ok(mut file) = open_no_follow(path) else {
        return;
    };
    let Ok(len) = file.metadata().map(|meta| meta.len()) else {
        return;
    };
    let mut position = len;
    let mut scanner = Scanner {
        combined: Vec::with_capacity(SNAPSHOT_CHUNK_BYTES as usize + MAX_SNAPSHOT_LINE_BYTES),
        carry: Vec::with_capacity(MAX_SNAPSHOT_LINE_BYTES),
        discarding_oversized: false,
        stack,
        filter,
        redactor,
        keep,
    };
    let mut chunk = vec![0_u8; SNAPSHOT_CHUNK_BYTES as usize];
    while position > 0 && !*truncated {
        let start = position.saturating_sub(SNAPSHOT_CHUNK_BYTES);
        let Ok(chunk_len) = usize::try_from(position - start) else {
            break;
        };
        let buffer = &mut chunk[..chunk_len];
        if file.seek(SeekFrom::Start(start)).is_err() || file.read_exact(buffer).is_err() {
            break;
        }
        scanner.process(buffer, start == 0, position == len, entries, truncated);
        if *truncated {
            break;
        }
        position = start;
    }
}

impl Scanner<'_> {
    fn process(
        &mut self,
        buffer: &[u8],
        at_bof: bool,
        at_eof: bool,
        entries: &mut VecDeque<Value>,
        truncated: &mut bool,
    ) {
        if self.discarding_oversized {
            match buffer.iter().rposition(|byte| *byte == b'\n') {
                Some(index) => {
                    self.process_line(&self.carry, entries, truncated);
                    self.carry.clear();
                    self.discarding_oversized = false;
                    if *truncated {
                        return;
                    }
                    self.combined.clear();
                    self.combined.extend_from_slice(&buffer[..index]);
                }
                None if at_bof => {
                    self.process_line(&self.carry, entries, truncated);
                    self.carry.clear();
                    self.discarding_oversized = false;
                    return;
                }
                None => return,
            }
        } else {
            self.combined.clear();
            self.combined.extend_from_slice(buffer);
            self.combined.extend_from_slice(&self.carry);
        }
        let mut end = self.combined.len();
        let mut first = true;
        loop {
            match self.combined[..end].iter().rposition(|byte| *byte == b'\n') {
                Some(index) => {
                    let segment = &self.combined[index + 1..end];
                    if !(first && at_eof && segment.is_empty()) {
                        self.process_line(segment, entries, truncated);
                    }
                    if *truncated {
                        self.carry.clear();
                        return;
                    }
                    first = false;
                    end = index;
                }
                None => {
                    let segment = &self.combined[..end];
                    if at_bof {
                        if !(first && at_eof && segment.is_empty()) {
                            self.process_line(segment, entries, truncated);
                        }
                        self.carry.clear();
                        self.discarding_oversized = false;
                        return;
                    }
                    // A single line longer than the retention cap emits only its
                    // contiguous trailing bytes. If the cut splits a multi-byte
                    // UTF-8 character, lossy decoding yields U+FFFD for the cut.
                    let oversized = segment.len() > MAX_SNAPSHOT_LINE_BYTES;
                    let tail = if oversized {
                        &segment[segment.len() - MAX_SNAPSHOT_LINE_BYTES..]
                    } else {
                        segment
                    };
                    self.carry.clear();
                    self.carry.extend_from_slice(tail);
                    self.discarding_oversized = oversized;
                    return;
                }
            }
        }
    }

    fn process_line(&self, raw: &[u8], entries: &mut VecDeque<Value>, truncated: &mut bool) {
        let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
        // Redact the full line before any truncation so a secret straddling
        // the retention boundary cannot leak a partial fragment. Parsing the
        // redacted text also keeps container and timestamp fields safe.
        let decoded = String::from_utf8_lossy(raw);
        let redacted = self.redactor.redact(&decoded);
        let bounded = if redacted.len() > MAX_SNAPSHOT_LINE_BYTES {
            let mut start = redacted.len() - MAX_SNAPSHOT_LINE_BYTES;
            while !redacted.is_char_boundary(start) {
                start += 1;
            }
            &redacted[start..]
        } else {
            &redacted
        };
        let entry = parse_log_line(self.stack, bounded);
        if self.filter.matches(&entry) {
            if entries.len() < self.keep {
                entries.push_front(value(&entry));
            } else {
                *truncated = true;
            }
        }
    }
}
