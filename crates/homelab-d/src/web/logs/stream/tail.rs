//! Rotation-safe bounded log file tail reader for SSE polling.

use std::fmt;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use hl_core::open_no_follow;

use super::super::super::redact::Redactor;
use super::super::shape::{MAX_LOG_LINE_BYTES, redact_tail};

/// Maximum bytes read from the log file in one SSE poll tick.
pub(super) const MAX_SSE_READ_BYTES: u64 = 64 * 1024;
/// Reused buffer capacity above which the buffer shrinks back to the read cap.
const SSE_BUFFER_SHRINK_THRESHOLD: usize = 128 * 1024;

#[derive(Debug)]
pub(super) enum TailError {
    Metadata {
        path: PathBuf,
        source: std::io::Error,
    },
    Open {
        path: PathBuf,
        source: std::io::Error,
    },
    Seek {
        path: PathBuf,
        source: std::io::Error,
    },
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl fmt::Display for TailError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Metadata { path, source } => {
                write!(formatter, "failed to stat log {}: {source}", path.display())
            }
            Self::Open { path, source } => {
                write!(formatter, "failed to open log {}: {source}", path.display())
            }
            Self::Seek { path, source } => {
                write!(formatter, "failed to seek log {}: {source}", path.display())
            }
            Self::Read { path, source } => {
                write!(formatter, "failed to read log {}: {source}", path.display())
            }
        }
    }
}

#[derive(Default)]
pub(super) struct TailReader {
    file: Option<File>,
    identity: Option<(u64, u64)>,
    offset: u64,
    buffer: Vec<u8>,
    carry: Vec<u8>,
}

impl TailReader {
    /// Reads one bounded chunk, returning complete newline-terminated lines.
    ///
    /// A missing file is an expected idle state. Other filesystem failures are
    /// returned so the caller can log them instead of silently stalling.
    pub(super) fn poll(mut self, path: &Path, redactor: &Redactor) -> PollResult {
        let meta = match std::fs::metadata(path) {
            Ok(meta) => meta,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return (self, Ok((String::new(), false)));
            }
            Err(source) => {
                return (
                    self,
                    Err(TailError::Metadata {
                        path: path.to_path_buf(),
                        source,
                    }),
                );
            }
        };
        let identity = (meta.dev(), meta.ino());
        let mut len = meta.len();
        if self.identity != Some(identity) || self.file.is_none() {
            let file = match open_no_follow(path) {
                Ok(file) => file,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    return (self, Ok((String::new(), false)));
                }
                Err(source) => {
                    return (
                        self,
                        Err(TailError::Open {
                            path: path.to_path_buf(),
                            source,
                        }),
                    );
                }
            };
            let opened = match file.metadata() {
                Ok(opened) => opened,
                Err(source) => {
                    return (
                        self,
                        Err(TailError::Metadata {
                            path: path.to_path_buf(),
                            source,
                        }),
                    );
                }
            };
            self.identity = Some((opened.dev(), opened.ino()));
            len = opened.len();
            self.file = Some(file);
            self.offset = 0;
            self.buffer.clear();
            self.carry.clear();
        }
        if len < self.offset {
            self.offset = 0;
            self.carry.clear();
        }
        if len <= self.offset {
            return (self, Ok((String::new(), false)));
        }
        let Some(file) = self.file.as_mut() else {
            return (self, Ok((String::new(), false)));
        };
        if let Err(source) = file.seek(SeekFrom::Start(self.offset)) {
            return (
                self,
                Err(TailError::Seek {
                    path: path.to_path_buf(),
                    source,
                }),
            );
        }
        self.buffer.clear();
        let mut limited = (&*file).take(MAX_SSE_READ_BYTES);
        if let Err(source) = limited.read_to_end(&mut self.buffer) {
            self.buffer.clear();
            return (
                self,
                Err(TailError::Read {
                    path: path.to_path_buf(),
                    source,
                }),
            );
        }
        let hit_cap = self.buffer.len() as u64 >= MAX_SSE_READ_BYTES;
        if self.buffer.capacity() > SSE_BUFFER_SHRINK_THRESHOLD {
            self.buffer.shrink_to(MAX_SSE_READ_BYTES as usize);
        }
        self.offset = self.offset.saturating_add(self.buffer.len() as u64);
        self.carry.extend_from_slice(&self.buffer);
        let mut output = String::new();
        let mut start = 0;
        while let Some(relative) = self.carry[start..].iter().position(|byte| *byte == b'\n') {
            let end = start + relative + 1;
            let raw = String::from_utf8_lossy(&self.carry[start..end]);
            let line = raw.strip_suffix('\n').unwrap_or(&raw);
            let line = line.strip_suffix('\r').unwrap_or(line);
            output.push_str(&redact_tail(redactor, line));
            output.push('\n');
            start = end;
        }
        if start > 0 {
            self.carry.drain(..start);
        }
        if self.carry.len() > MAX_LOG_LINE_BYTES {
            let decoded = String::from_utf8_lossy(&self.carry);
            let shaped = redact_tail(redactor, &decoded);
            self.carry.clear();
            self.carry.extend_from_slice(shaped.as_bytes());
        }
        let more = hit_cap || self.offset < len;
        (self, Ok((output, more)))
    }
}

type PollResult = (TailReader, Result<(String, bool), TailError>);
