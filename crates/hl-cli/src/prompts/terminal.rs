//! Terminal line editing for ghost-text prompts.

use std::io::{Read, Write};

use anyhow::{Context, Result, bail};

use super::Validator;
use super::ghost::{CsiAction, EnterAction, GhostState, classify_csi};

mod raw;
mod render;

use raw::{RawMode, peek_byte, read_char, read_csi};
use render::{Redraw, note};

/// Runs the live dim-italic ghost editor on a raw terminal.
pub(super) fn run_ghost(state: &mut GhostState, validator: Option<Validator>) -> Result<String> {
    let _guard = RawMode::enter()?;
    let stdin = std::io::stdin();
    let mut input = stdin.lock();
    let mut redraw = Redraw::new();
    redraw.draw(state)?;
    loop {
        let Some(character) = read_char(&mut input)? else {
            redraw.collapse()?;
            bail!("prompt '{}' ended before input was read", state.label());
        };
        match character {
            '\u{3}' => {
                redraw.collapse()?;
                bail!(
                    "prompt '{}' was interrupted (Ctrl+C); no further changes were made; \
                     re-run the command to continue",
                    state.label()
                );
            }
            '\u{4}' => {
                redraw.collapse()?;
                return Err(cancelled(state.label()));
            }
            '\u{1b}' => match peek_byte(&mut input)? {
                None => {
                    redraw.collapse()?;
                    return Err(cancelled(state.label()));
                }
                Some(b'[') => {
                    let sequence = read_csi(&mut input)?;
                    if classify_csi(&sequence) == CsiAction::Delete {
                        state.dismiss_ghost();
                        redraw.draw(state)?;
                    }
                }
                Some(b'O') => {
                    let mut trailing = [0_u8; 1];
                    if input.read(&mut trailing)? == 0 {
                        redraw.collapse()?;
                        return Err(cancelled(state.label()));
                    }
                }
                Some(_) => {}
            },
            '\r' | '\n' => match state.enter() {
                EnterAction::Accepted => {
                    redraw.draw(state)?;
                }
                EnterAction::Submit(value) => {
                    if let Some(check) = validator
                        && let Err(message) = check(&value)
                    {
                        note(&message)?;
                        state.restore_after_error(&value);
                        redraw.draw(state)?;
                        continue;
                    }
                    print!("\r\n");
                    let _ = std::io::stdout().flush();
                    return Ok(value);
                }
            },
            '\u{7f}' | '\u{8}' => {
                state.backspace();
                redraw.draw(state)?;
            }
            '\u{15}' => {
                state.clear();
                redraw.draw(state)?;
            }
            character if character.is_control() => {}
            character => {
                state.insert_char(character);
                redraw.draw(state)?;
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
