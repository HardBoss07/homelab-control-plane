//! Bounded backward log file scanning for one stack.

use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use hl_core::open_no_follow;
use hl_log::{LogEntry, LogFilter};

use super::super::super::redact::Redactor;
use super::super::shape::{MAX_LOG_LINE_BYTES, parse_shaped_line, redact_tail_bytes};

/// Bytes read from the end of a log file per tail-first snapshot chunk.
const SNAPSHOT_CHUNK_BYTES: u64 = 64 * 1024;

pub(super) fn tail_lines(
    path: &Path,
    stack: &str,
    filter: &LogFilter,
    redactor: &Redactor,
    keep: usize,
) -> (Vec<LogEntry>, bool) {
    let Ok(mut file) = open_no_follow(path) else {
        return (Vec::new(), false);
    };
    let Ok(len) = file.metadata().map(|meta| meta.len()) else {
        return (Vec::new(), false);
    };
    let mut position = len;
    let mut entries = VecDeque::with_capacity(keep);
    let mut truncated = false;
    let mut scanner = Scanner {
        combined: Vec::with_capacity(SNAPSHOT_CHUNK_BYTES as usize + MAX_LOG_LINE_BYTES),
        carry: Vec::with_capacity(MAX_LOG_LINE_BYTES),
        discarding_oversized: false,
        stack,
        filter,
        redactor,
        keep,
    };
    let mut chunk = vec![0_u8; SNAPSHOT_CHUNK_BYTES as usize];
    while position > 0 && !truncated {
        let start = position.saturating_sub(SNAPSHOT_CHUNK_BYTES);
        let Ok(chunk_len) = usize::try_from(position - start) else {
            break;
        };
        let buffer = &mut chunk[..chunk_len];
        if file.seek(SeekFrom::Start(start)).is_err() || file.read_exact(buffer).is_err() {
            break;
        }
        scanner.process(
            buffer,
            start == 0,
            position == len,
            &mut entries,
            &mut truncated,
        );
        position = start;
    }
    (entries.into_iter().collect(), truncated)
}

struct Scanner<'a> {
    combined: Vec<u8>,
    carry: Vec<u8>,
    /// True while the head of an oversized newline-free line is being
    /// dropped; `carry` then holds only the retained trailing bytes.
    discarding_oversized: bool,
    stack: &'a str,
    filter: &'a LogFilter,
    redactor: &'a Redactor,
    keep: usize,
}

impl Scanner<'_> {
    fn process(
        &mut self,
        buffer: &[u8],
        at_bof: bool,
        at_eof: bool,
        entries: &mut VecDeque<LogEntry>,
        truncated: &mut bool,
    ) {
        // While an oversized newline-free line is being dropped, `carry`
        // holds only the retained trailing bytes. A newline in the earlier
        // chunk closes the line, so emit `carry` and drop the line head;
        // without a newline the earlier bytes stay discarded.
        if self.discarding_oversized {
            match buffer.iter().rposition(|byte| *byte == b'\n') {
                Some(index) => {
                    self.process_line(&self.carry, entries, truncated);
                    self.carry.clear();
                    self.discarding_oversized = false;
                    if !*truncated && index > 0 {
                        self.process(&buffer[..index], at_bof, false, entries, truncated);
                    }
                    return;
                }
                None => {
                    if at_bof {
                        self.process_line(&self.carry, entries, truncated);
                        self.carry.clear();
                        self.discarding_oversized = false;
                    }
                    return;
                }
            }
        }
        self.combined.clear();
        self.combined.extend_from_slice(buffer);
        self.combined.extend_from_slice(&self.carry);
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
                        return;
                    }
                    // Retain only the trailing cap for a newline-free run.
                    // Redact before truncating so a secret straddling the cut
                    // cannot leak a partial fragment; lossy decoding yields
                    // U+FFFD only if the cut splits a multi-byte character.
                    self.carry.clear();
                    if segment.len() > MAX_LOG_LINE_BYTES {
                        let tail = redact_tail_bytes(self.redactor, segment);
                        self.carry.extend_from_slice(&tail);
                        self.discarding_oversized = true;
                    } else {
                        self.carry.extend_from_slice(segment);
                    }
                    return;
                }
            }
        }
    }

    fn process_line(&self, raw: &[u8], entries: &mut VecDeque<LogEntry>, truncated: &mut bool) {
        let decoded = String::from_utf8_lossy(raw);
        let entry = parse_shaped_line(self.redactor, self.stack, &decoded);
        if self.filter.matches(&entry) {
            if entries.len() < self.keep {
                entries.push_front(entry);
            } else {
                *truncated = true;
            }
        }
    }
}
