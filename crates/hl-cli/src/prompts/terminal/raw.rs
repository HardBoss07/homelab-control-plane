//! Raw terminal mode and byte level input readers for the ghost editor.

use std::io::{Read, Write};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

use crate::prompts::ghost::utf8_lead_width;

/// Saves the terminal mode, switches to raw editing, and restores on drop.
pub(super) struct RawMode {
    saved: String,
}

impl RawMode {
    pub(super) fn enter() -> Result<Self> {
        let saved = Command::new("stty")
            .arg("-g")
            .stdin(Stdio::inherit())
            .output()
            .context("failed to read terminal mode with stty")?;
        if !saved.status.success() {
            bail!("stty -g failed while preparing the prompt");
        }
        let saved = String::from_utf8(saved.stdout)
            .context("stty -g returned non-UTF-8 terminal state")?
            .trim()
            .to_owned();
        if saved.is_empty() {
            bail!("stty -g returned an empty terminal state");
        }
        run_stty(&[
            "-icanon", "-echo", "-isig", "-ixon", "min", "1", "time", "0",
        ])?;
        Ok(Self { saved })
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let mut stdout = std::io::stdout().lock();
        let _ = stdout.write_all(b"\x1b[0m\x1b[?25h");
        let _ = stdout.flush();
        drop(stdout);
        let _ = Command::new("stty")
            .arg(&self.saved)
            .stdin(Stdio::inherit())
            .status();
    }
}

/// Reads the terminal width in columns from `stty size`.
pub(super) fn terminal_columns() -> Option<usize> {
    let output = Command::new("stty")
        .arg("size")
        .stdin(Stdio::inherit())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let mut parts = text.split_whitespace();
    let _rows = parts.next()?;
    parts.next()?.parse().ok()
}

/// Reads one UTF-8 character, blocking until at least one byte is available.
pub(super) fn read_char(reader: &mut impl Read) -> Result<Option<char>> {
    let mut first = [0_u8; 1];
    if reader.read(&mut first)? == 0 {
        return Ok(None);
    }
    let byte = first[0];
    if byte < 0x80 {
        return Ok(Some(byte as char));
    }
    let width = utf8_lead_width(byte)
        .ok_or_else(|| anyhow::anyhow!("invalid UTF-8 lead byte 0x{byte:02x} in terminal input"))?;
    let mut bytes = Vec::with_capacity(width);
    bytes.push(byte);
    for _ in 1..width {
        let mut next = [0_u8; 1];
        if reader.read(&mut next)? == 0 {
            return Ok(None);
        }
        bytes.push(next[0]);
    }
    let text = std::str::from_utf8(&bytes)
        .map_err(|error| anyhow::anyhow!("invalid UTF-8 terminal input: {error}"))?;
    Ok(text.chars().next())
}

/// Peeks at the next byte without consuming it, using a short stty timeout.
pub(super) fn peek_byte(reader: &mut impl Read) -> Result<Option<u8>> {
    run_stty(&["min", "0", "time", "1"])?;
    let mut byte = [0_u8; 1];
    let read = reader.read(&mut byte);
    let _ = Command::new("stty")
        .args(["min", "1", "time", "0"])
        .stdin(Stdio::inherit())
        .status();
    if read? == 0 {
        return Ok(None);
    }
    Ok(Some(byte[0]))
}

/// Reads a CSI escape sequence through its final byte.
pub(super) fn read_csi(reader: &mut impl Read) -> Result<Vec<u8>> {
    let mut sequence = Vec::new();
    loop {
        let mut byte = [0_u8; 1];
        if reader.read(&mut byte)? == 0 {
            bail!("terminal escape sequence ended before its final byte");
        }
        sequence.push(byte[0]);
        if (0x40..=0x7e).contains(&byte[0]) {
            return Ok(sequence);
        }
        if sequence.len() >= 32 {
            bail!("terminal escape sequence exceeded 32 bytes");
        }
    }
}

/// Runs `stty` and fails when the command reports an error.
pub(super) fn run_stty(args: &[&str]) -> Result<()> {
    let status = Command::new("stty")
        .args(args)
        .stdin(Stdio::inherit())
        .status()
        .context("failed to run stty")?;
    if !status.success() {
        bail!("stty failed with arguments {args:?}");
    }
    Ok(())
}
