//! Terminal display policy: color gating and ghost terminal detection.
//!
//! Color policy is strict: `NO_COLOR` drops SGR color codes while keeping text
//! modifiers such as bold, dim, and italic. The ghost editor requires a color
//! terminal with both stdin and stdout attached to a TTY.

use std::io::IsTerminal;

use super::palette::{RESET, Role};

/// Minimum terminal width required to draw the connector rail.
pub const MIN_RAIL_COLUMNS: usize = 60;

/// Returns true when ANSI colors should be emitted.
///
/// Colors are enabled unless `NO_COLOR` is set to a non-empty value, `TERM` is
/// `dumb`, or the caller passes an explicit disable flag such as `--no-color`.
pub fn color_enabled(extra_disable: bool) -> bool {
    if extra_disable {
        return false;
    }
    std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty())
        && std::env::var("TERM").map_or(true, |term| term != "dumb")
}

/// Returns true when ANSI colors should be written to stdout.
///
/// Colors require the color policy to allow them and stdout to be attached to
/// a terminal, so piped or redirected output stays plain text.
pub fn stdout_color_enabled(extra_disable: bool) -> bool {
    color_enabled(extra_disable) && std::io::stdout().is_terminal()
}

/// Returns true when ANSI colors should be written to stderr.
///
/// Interactive prompts write to stderr, so color requires both the color
/// policy and stderr attached to a terminal.
pub fn stderr_color_enabled(extra_disable: bool) -> bool {
    color_enabled(extra_disable) && std::io::stderr().is_terminal()
}

/// Returns true when `TERM` advertises 256-color support.
pub fn supports_256_color() -> bool {
    std::env::var("TERM").is_ok_and(|term| term.contains("256color"))
}

/// Returns true when the connector rail should be drawn.
///
/// The rail requires stdout colors and at least `MIN_RAIL_COLUMNS` columns when
/// the width is known.
pub fn rail_enabled(columns: Option<usize>) -> bool {
    stdout_color_enabled(false) && columns.is_none_or(|width| width >= MIN_RAIL_COLUMNS)
}

/// Returns true when the interactive ghost terminal path should be used.
///
/// The ghost editor requires colors to be enabled and both stdin and stdout
/// to be attached to a terminal.
pub fn ghost_terminal() -> bool {
    color_enabled(false) && std::io::stdin().is_terminal() && std::io::stdout().is_terminal()
}

/// Renders `text` with `role` styling, honoring the color policy.
///
/// When colors are enabled the role's full SGR prefix is applied, using the
/// 16-color rail fallback when the terminal lacks 256-color support. When
/// colors are disabled only the role's text modifiers survive, so dim and
/// italic ghost text stays styled while color roles fall back to plain text.
pub fn paint(role: Role, text: &str, color_enabled: bool) -> String {
    let prefix = if color_enabled {
        role.sgr_for(supports_256_color())
    } else {
        role.plain_sgr()
    };
    if prefix.is_empty() {
        return text.to_owned();
    }
    format!("{prefix}{text}{RESET}")
}
