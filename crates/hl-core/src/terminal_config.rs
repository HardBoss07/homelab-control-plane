//! Declarative terminal styling tokens shared by hl-cli, hl-tui, and hl-log.
//!
//! This module is the single source of truth for glyph characters, ANSI color
//! roles, display policy, and interaction timing. Every terminal-facing
//! surface imports from here instead of scattering literals. The companion
//! design document is docs/TERMINAL_DESIGN.md.

pub mod glyphs;
pub mod palette;
pub mod policy;
pub mod timing;

pub use glyphs::{
    BADGE_FAIL, BADGE_PASS, BADGE_SKIP, BADGE_WARN, BOX_EMPTY, BOX_FULL, CHECK, CONNECTOR, CROSS,
    CURSOR, MARK_ADDED, MARK_CHANGED, MARK_REMOVED, MASK, PROMPT, RULE, RULE_WIDTH, TAG_DEFAULT,
    TAG_HINT, TAG_RECOMMENDED, rule,
};
pub use palette::{
    RESET, Role, SEVERITY_DEBUG, SEVERITY_ERROR, SEVERITY_INFO, SEVERITY_TRACE, SEVERITY_WARN,
    STACK_PALETTE, TIMESTAMP_COLOR, sgr_code, stack_palette,
};
pub use policy::{
    MIN_RAIL_COLUMNS, color_enabled, ghost_terminal, paint, rail_enabled, stderr_color_enabled,
    stdout_color_enabled, supports_256_color,
};
pub use timing::{EVENT_POLL_MS, RESIZE_DEBOUNCE_MS};
