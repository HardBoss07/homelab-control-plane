use std::fmt;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use crate::error::{BackupError, BackupResult};

/// Maximum bytes retained for stdout or stderr by bounded command execution.
pub const OUTPUT_TAIL_LIMIT_BYTES: usize = 64 * 1024;
/// Fixed stack buffer size used while draining bounded command output.
const OUTPUT_READ_CHUNK_BYTES: usize = 8 * 1024;

/// External command to execute with an explicit environment.
#[derive(Clone, PartialEq, Eq)]
pub struct CommandSpec {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

impl CommandSpec {
    /// Creates an empty command specification for a program.
    #[must_use]
    pub fn new(program: impl Into<String>) -> Self {
        Self {
            program: program.into(),
            args: Vec::new(),
            env: Vec::new(),
        }
    }

    /// Appends a single argument.
    #[must_use]
    pub fn arg(mut self, arg: impl Into<String>) -> Self {
        self.args.push(arg.into());
        self
    }

    /// Appends several arguments.
    #[must_use]
    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    /// Sets an environment variable for the child process.
    #[must_use]
    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    /// Returns the value of an environment variable by key.
    #[must_use]
    pub fn env_value(&self, key: &str) -> Option<&str> {
        self.env
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }
}

impl fmt::Debug for CommandSpec {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let env_keys: Vec<&str> = self.env.iter().map(|(key, _)| key.as_str()).collect();
        formatter
            .debug_struct("CommandSpec")
            .field("program", &self.program)
            .field("args", &self.args)
            .field("env_keys", &env_keys)
            .finish()
    }
}

/// Captured result of an external command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutput {
    pub status: i32,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl CommandOutput {
    /// Creates a successful output with the given stdout bytes.
    #[must_use]
    pub fn success(stdout: Vec<u8>) -> Self {
        Self {
            status: 0,
            stdout,
            stderr: Vec::new(),
        }
    }

    /// Returns true when the process exited with status zero.
    #[must_use]
    pub const fn is_success(&self) -> bool {
        self.status == 0
    }
}

/// Executes external commands. Tests substitute a deterministic in-memory runner.
pub trait CommandRunner: Send + Sync {
    fn run(&self, command: &CommandSpec) -> BackupResult<CommandOutput>;

    /// Runs a long-running command while retaining only bounded output tails.
    fn run_bounded(&self, command: &CommandSpec) -> BackupResult<CommandOutput> {
        self.run(command)
    }
}

/// Runs commands through the operating system process table.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemRunner;

impl CommandRunner for SystemRunner {
    fn run(&self, command: &CommandSpec) -> BackupResult<CommandOutput> {
        let mut process = Command::new(&command.program);
        process.args(&command.args);
        for (key, value) in &command.env {
            process.env(key, value);
        }
        let output = process.output().map_err(|source| BackupError::Io {
            path: PathBuf::from(&command.program),
            source,
        })?;
        Ok(CommandOutput {
            status: output.status.code().unwrap_or(-1),
            stdout: output.stdout,
            stderr: output.stderr,
        })
    }

    fn run_bounded(&self, command: &CommandSpec) -> BackupResult<CommandOutput> {
        let mut process = Command::new(&command.program);
        process.args(&command.args);
        for (key, value) in &command.env {
            process.env(key, value);
        }
        process.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = process
            .spawn()
            .map_err(|source| backup_io(command, source))?;
        let Some(stdout) = child.stdout.take() else {
            stop_child(&mut child);
            return Err(backup_io(
                command,
                io::Error::other("child stdout pipe is unavailable"),
            ));
        };
        let Some(stderr) = child.stderr.take() else {
            stop_child(&mut child);
            return Err(backup_io(
                command,
                io::Error::other("child stderr pipe is unavailable"),
            ));
        };
        let stderr_handle = match std::thread::Builder::new()
            .name("hl-backup-stderr".to_owned())
            .spawn(move || read_bounded_tail(stderr, OUTPUT_TAIL_LIMIT_BYTES))
        {
            Ok(handle) => handle,
            Err(source) => {
                stop_child(&mut child);
                return Err(backup_io(command, source));
            }
        };
        let stdout_result = read_bounded_tail(stdout, OUTPUT_TAIL_LIMIT_BYTES);
        if stdout_result.is_err() {
            let _ = child.kill();
        }
        let stderr_join = stderr_handle.join();
        let status_result = child.wait();
        let status = status_result.map_err(|source| backup_io(command, source))?;
        let stdout = stdout_result.map_err(|source| backup_io(command, source))?;
        let stderr = match stderr_join {
            Ok(result) => result.map_err(|source| backup_io(command, source))?,
            Err(_) => {
                return Err(backup_io(
                    command,
                    io::Error::other("stderr reader thread panicked"),
                ));
            }
        };
        Ok(CommandOutput {
            status: status.code().unwrap_or(-1),
            stdout,
            stderr,
        })
    }
}

fn backup_io(command: &CommandSpec, source: io::Error) -> BackupError {
    BackupError::Io {
        path: PathBuf::from(&command.program),
        source,
    }
}

fn stop_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn read_bounded_tail<R: Read>(mut reader: R, cap: usize) -> io::Result<Vec<u8>> {
    let mut tail = Vec::with_capacity(cap);
    let mut chunk = [0_u8; OUTPUT_READ_CHUNK_BYTES];
    loop {
        let read = reader.read(&mut chunk)?;
        if read == 0 {
            return Ok(tail);
        }
        append_tail(&mut tail, cap, &chunk[..read]);
    }
}

fn append_tail(tail: &mut Vec<u8>, cap: usize, chunk: &[u8]) {
    if cap == 0 {
        tail.clear();
        return;
    }
    if chunk.len() >= cap {
        tail.clear();
        tail.extend_from_slice(&chunk[chunk.len() - cap..]);
        return;
    }
    let overflow = (tail.len() + chunk.len()).saturating_sub(cap);
    if overflow > 0 {
        tail.drain(..overflow);
    }
    tail.extend_from_slice(chunk);
}
