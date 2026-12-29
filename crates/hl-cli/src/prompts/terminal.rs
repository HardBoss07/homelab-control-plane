//! Terminal line editing for ghost-text prompts.

use std::io::{Read, Write};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};

use super::Validator;
use super::ghost::{CsiAction, EnterAction, GhostState, classify_csi, utf8_lead_width};

/// Runs the live dim-italic ghost editor on a raw terminal.
pub(super) fn run_ghost(state: &mut GhostState, validator: Option<Validator>) -> Result<String> {
    let _guard = RawMode::enter()?;
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    draw(state)?;
    loop {
        let Some(character) = read_char(&mut input)? else {
            print!("\r\n");
            bail!("prompt '{}' ended before input was read", state.label());
        };
        match character {
            '\u{3}' => {
                print!("\r\n");
                bail!(
                    "prompt '{}' was interrupted (Ctrl+C); no further changes were made; \
                     re-run the command to continue",
                    state.label()
                );
            }
            '\u{4}' => {
                print!("\r\n");
                return Err(cancelled(state.label()));
            }
            '\u{1b}' => match peek_byte(&mut input)? {
                None => {
                    print!("\r\n");
                    return Err(cancelled(state.label()));
                }
                Some(b'[') => {
                    let sequence = read_csi(&mut input)?;
                    if classify_csi(&sequence) == CsiAction::Delete {
                        state.dismiss_ghost();
                        draw(state)?;
                    }
                }
                Some(b'O') => {
                    let mut trailing = [0_u8; 1];
                    if input.read(&mut trailing)? == 0 {
                        print!("\r\n");
                        return Err(cancelled(state.label()));
                    }
                }
                Some(_) => {}
            },
            '\r' | '\n' => match state.enter() {
                EnterAction::Accepted => {
                    draw(state)?;
                }
                EnterAction::Submit(value) => {
                    if let Some(check) = validator
                        && let Err(message) = check(&value)
                    {
                        print!("\r\n{message}\r\n");
                        state.restore_after_error(&value);
                        draw(state)?;
                        continue;
                    }
                    print!("\r\n");
                    let _ = std::io::stdout().flush();
                    return Ok(value);
                }
            },
            '\u{7f}' | '\u{8}' => {
                state.backspace();
                draw(state)?;
            }
            '\u{15}' => {
                state.clear();
                draw(state)?;
            }
            character if character.is_control() => {}
            character => {
                state.insert_char(character);
                draw(state)?;
            }
        }
    }
}

/// Runs the plain line reader used when output is not a color terminal.
pub(super) fn run_plain(state: &mut GhostState, validator: Option<Validator>) -> Result<String> {
    loop {
        print!("? {}", state.label());
        if let Some(default) = state.default_value() {
            print!(" [{default}]");
        } else if let Some(hint) = state.hint() {
            print!(" [{hint}]");
        }
        print!(" ");
        std::io::stdout().flush()?;
        let mut line = String::new();
        let read = std::io::stdin()
            .read_line(&mut line)
            .context("failed to read terminal input")?;
        if read == 0 {
            bail!("prompt '{}' ended before input was read", state.label());
        }
        let mut value = line.trim_end_matches(['\r', '\n']).to_owned();
        if value.is_empty()
            && let Some(default) = state.default_value()
        {
            value = default.to_owned();
        }
        if let Some(check) = validator
            && let Err(message) = check(&value)
        {
            println!("{message}");
            state.restore_after_error(&value);
            continue;
        }
        state.restore_after_error(&value);
        return Ok(value);
    }
}

fn cancelled(label: &str) -> anyhow::Error {
    anyhow::anyhow!(
        "prompt '{label}' was cancelled; no further changes were made; \
         re-run the command to continue"
    )
}

fn draw(state: &GhostState) -> Result<()> {
    let mut output = std::io::stdout().lock();
    write!(output, "\r\x1b[2K{}", state.render(true))?;
    let columns = state.ghost_columns();
    if columns > 0 {
        write!(output, "\x1b[{columns}D")?;
    }
    output.flush()?;
    Ok(())
}

fn read_char(reader: &mut impl Read) -> Result<Option<char>> {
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

fn peek_byte(reader: &mut impl Read) -> Result<Option<u8>> {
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

fn read_csi(reader: &mut impl Read) -> Result<Vec<u8>> {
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

fn run_stty(args: &[&str]) -> Result<()> {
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

struct RawMode {
    saved: String,
}

impl RawMode {
    fn enter() -> Result<Self> {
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
        let _ = Command::new("stty")
            .arg(&self.saved)
            .stdin(Stdio::inherit())
            .status();
    }
}
