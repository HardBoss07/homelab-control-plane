//! Bounded, non-deadlocking streaming for child log processes.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::thread;

use hl_core::rolling_tail::{ROLLING_TAIL_LIMIT_BYTES, read_bounded_tail};

use crate::error::{LogError, LogResult};
use crate::filter::{LogEntry, LogFilter, format_entry, parse_log_line, sort_entries};

/// Maximum number of stderr bytes retained for error context.
pub const STDERR_TAIL_LIMIT: usize = ROLLING_TAIL_LIMIT_BYTES;

/// Streams one log command through `filter`, writing complete lines to `output`.
///
/// Stdout is read on the calling thread while stderr is drained concurrently on
/// a dedicated thread so a noisy child cannot fill either pipe and deadlock.
pub fn stream_command<W>(
    command: &mut Command,
    stack: &str,
    filter: &LogFilter,
    color: bool,
    follow: bool,
    output: &Mutex<W>,
) -> LogResult<()>
where
    W: Write,
{
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|source| LogError::Spawn {
            stack: stack.to_owned(),
            source,
        })?;

    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(LogError::Pipe {
            stack: stack.to_owned(),
            stream: "stdout",
        });
    };
    let Some(stderr) = child.stderr.take() else {
        drop(stdout);
        let _ = child.kill();
        let _ = child.wait();
        return Err(LogError::Pipe {
            stack: stack.to_owned(),
            stream: "stderr",
        });
    };

    let stderr_thread = thread::spawn(move || read_bounded_tail(stderr, STDERR_TAIL_LIMIT));

    let streamed = stream_lines(stdout, stack, filter, color, follow, output);
    if streamed.is_err() {
        let _ = child.kill();
    }

    let status = child.wait().map_err(|source| LogError::Wait {
        stack: stack.to_owned(),
        source,
    });
    let stderr_tail = stderr_thread
        .join()
        .map_err(|_| LogError::ThreadPanic {
            stack: stack.to_owned(),
        })
        .and_then(|result| {
            result.map_err(|source| LogError::Read {
                stack: stack.to_owned(),
                source,
            })
        });

    flush_output(output)?;
    streamed?;
    let status = status?;
    let stderr_tail = stderr_tail?;

    if !status.success() {
        return Err(LogError::Exit {
            stack: stack.to_owned(),
            status,
            stderr: String::from_utf8_lossy(&stderr_tail).trim().to_owned(),
        });
    }

    stream_lines(stderr_tail.as_slice(), stack, filter, color, follow, output)?;
    flush_output(output)
}

/// Streams several commands concurrently, one thread per stack.
pub fn stream_follow<W>(
    commands: Vec<(String, Command)>,
    filter: &LogFilter,
    color: bool,
    output: &Mutex<W>,
) -> LogResult<()>
where
    W: Write + Send,
{
    let mut first_error = None;
    thread::scope(|scope| {
        let handles = commands
            .into_iter()
            .map(|(stack, mut command)| {
                let label = stack.clone();
                let handle = scope.spawn(move || {
                    stream_command(&mut command, &stack, filter, color, true, output)
                });
                (label, handle)
            })
            .collect::<Vec<_>>();

        for (stack, handle) in handles {
            match handle.join() {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    first_error.get_or_insert(error);
                }
                Err(_) => {
                    first_error.get_or_insert(LogError::ThreadPanic { stack });
                }
            }
        }
    });
    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

fn stream_lines<R, W>(
    reader: R,
    stack: &str,
    filter: &LogFilter,
    color: bool,
    follow: bool,
    output: &Mutex<W>,
) -> LogResult<()>
where
    R: Read,
    W: Write,
{
    let mut reader = BufReader::new(reader);
    let mut buffer = Vec::with_capacity(1024);
    let mut entries = Vec::new();
    loop {
        buffer.clear();
        let read = reader
            .read_until(b'\n', &mut buffer)
            .map_err(|source| LogError::Read {
                stack: stack.to_owned(),
                source,
            })?;
        if read == 0 {
            break;
        }
        let text = String::from_utf8_lossy(&buffer);
        let line = text.trim_end_matches(['\r', '\n']);
        if follow {
            write_filtered(output, stack, line, filter, color, true)?;
        } else {
            let entry = parse_log_line(stack, line);
            if filter.matches(&entry) {
                entries.push(entry);
            }
        }
    }
    if !follow {
        // Interleaved containers arrive in arrival order; sorting by
        // timestamp lets a multi-container stack read chronologically.
        sort_entries(&mut entries);
        write_entries(output, &entries, color)?;
    }
    Ok(())
}

fn write_entries<W>(output: &Mutex<W>, entries: &[LogEntry], color: bool) -> LogResult<()>
where
    W: Write,
{
    let mut writer = output.lock().map_err(|_| LogError::Poisoned)?;
    for entry in entries {
        writer
            .write_all(format_entry(entry, color).as_bytes())
            .map_err(LogError::Output)?;
        writer.write_all(b"\n").map_err(LogError::Output)?;
    }
    writer.flush().map_err(LogError::Output)?;
    Ok(())
}

fn write_filtered<W>(
    output: &Mutex<W>,
    stack: &str,
    line: &str,
    filter: &LogFilter,
    color: bool,
    flush: bool,
) -> LogResult<()>
where
    W: Write,
{
    let entry = parse_log_line(stack, line);
    if !filter.matches(&entry) {
        return Ok(());
    }
    let formatted = format_entry(&entry, color);
    let mut writer = output.lock().map_err(|_| LogError::Poisoned)?;
    writer
        .write_all(formatted.as_bytes())
        .map_err(LogError::Output)?;
    writer.write_all(b"\n").map_err(LogError::Output)?;
    if flush {
        writer.flush().map_err(LogError::Output)?;
    }
    Ok(())
}

fn flush_output<W>(output: &Mutex<W>) -> LogResult<()>
where
    W: Write,
{
    output
        .lock()
        .map_err(|_| LogError::Poisoned)?
        .flush()
        .map_err(LogError::Output)
}
