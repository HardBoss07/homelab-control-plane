//! Semantic color roles and the shared ANSI palettes.
//!
//! Each role maps to one ANSI color style for CLI and log output and to one
//! theme-adaptive ratatui color. The numbers are the single source of truth;
//! see docs/TERMINAL_DESIGN.md.

/// ANSI reset sequence that clears all styling.
pub const RESET: &str = "\x1b[0m";

/// Semantic color role shared by hl-cli, hl-tui, and hl-log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    /// Success results and healthy state.
    Ok,
    /// Warnings and degraded state.
    Warn,
    /// Failures and stopped state.
    Fail,
    /// Informational output.
    Info,
    /// Secondary or de-emphasized text.
    Muted,
    /// Highlighted emphasis.
    Accent,
    /// Ghost default text rendered dim and italic.
    Ghost,
    /// Connector rail rendered in gray.
    Rail,
}

impl Role {
    /// Returns the ANSI SGR prefix used when colors are enabled.
    #[must_use]
    pub const fn sgr(self) -> &'static str {
        match self {
            Self::Ok => "\x1b[32m",
            Self::Warn => "\x1b[33m",
            Self::Fail => "\x1b[31m",
            Self::Info => "\x1b[36m",
            Self::Muted => "\x1b[90m",
            Self::Accent => "\x1b[35m",
            Self::Ghost => "\x1b[2;3m",
            Self::Rail => "\x1b[38;5;242m",
        }
    }

    /// Returns the ANSI SGR prefix for the terminal's color capability.
    ///
    /// `Rail` uses a 256-color gray when supported and falls back to the
    /// 16-color bright black code otherwise.
    #[must_use]
    pub const fn sgr_for(self, has_256: bool) -> &'static str {
        match self {
            Self::Rail if has_256 => "\x1b[38;5;242m",
            Self::Rail => "\x1b[90m",
            _ => self.sgr(),
        }
    }

    /// Returns the ANSI SGR prefix used when colors are disabled.
    ///
    /// Color codes are dropped while text modifiers such as dim and italic
    /// are preserved, honoring the NO_COLOR color-only policy.
    #[must_use]
    pub const fn plain_sgr(self) -> &'static str {
        match self {
            Self::Ghost => "\x1b[2;3m",
            _ => "",
        }
    }

    /// Returns the 16-color ANSI palette code for theme-adaptive surfaces.
    #[must_use]
    pub const fn ansi_color(self) -> u8 {
        match self {
            Self::Ok => 32,
            Self::Warn => 33,
            Self::Fail => 31,
            Self::Info => 36,
            Self::Muted => 90,
            Self::Accent => 35,
            Self::Ghost => 90,
            Self::Rail => 90,
        }
    }
}

/// Deterministic 16-color palette for stack names, indexed by name hash.
pub const STACK_PALETTE: [u8; 12] = [31, 32, 33, 34, 35, 36, 91, 92, 93, 94, 95, 96];

/// Returns the palette entry for a stack hash index.
#[must_use]
pub const fn stack_palette(index: usize) -> u8 {
    STACK_PALETTE[index % STACK_PALETTE.len()]
}

/// ANSI color code for a TRACE severity label.
pub const SEVERITY_TRACE: u8 = 90;

/// ANSI color code for a DEBUG severity label.
pub const SEVERITY_DEBUG: u8 = 36;

/// ANSI color code for an INFO severity label.
pub const SEVERITY_INFO: u8 = 32;

/// ANSI color code for a WARN severity label.
pub const SEVERITY_WARN: u8 = 33;

/// ANSI color code for an ERROR severity label.
pub const SEVERITY_ERROR: u8 = 31;

/// ANSI color code for a dim gray timestamp.
pub const TIMESTAMP_COLOR: u8 = 90;

/// Builds an ANSI SGR prefix from a 16-color code.
#[must_use]
pub fn sgr_code(code: u8) -> String {
    format!("\x1b[{code}m")
}
