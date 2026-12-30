//! BMP glyph tokens shared by every terminal-facing surface.
//!
//! All characters are Basic Multilingual Plane and render in a standard
//! monospace font. No emoji, wide glyphs, or box borders are used here.

/// Check mark for a successful result (U+2713).
pub const CHECK: char = '\u{2713}';

/// Cross mark for a failed result (U+2717).
pub const CROSS: char = '\u{2717}';

/// Filled box for a selected radio or multi-select option (U+25A0).
pub const BOX_FULL: char = '\u{25A0}';

/// Empty box for an unselected radio or multi-select option (U+25A1).
pub const BOX_EMPTY: char = '\u{25A1}';

/// Vertical connector rail drawn left of prompt continuation lines (U+2502).
pub const CONNECTOR: char = '\u{2502}';

/// Prompt glyph printed before every interactive label.
pub const PROMPT: char = '?';

/// Cursor marker printed before the highlighted selectable option (U+203A).
pub const CURSOR: char = '\u{203A}';

/// Mask character that replaces secret values in human-readable output.
pub const MASK: char = '\u{2022}';

/// Horizontal banner rule character.
pub const RULE: char = '=';

/// Marker printed for a plan entry that is added.
pub const MARK_ADDED: char = '+';

/// Marker printed for a plan entry that is changed.
pub const MARK_CHANGED: char = '~';

/// Marker printed for a plan entry that is removed.
pub const MARK_REMOVED: char = '-';

/// Tag appended to a recommended option label.
pub const TAG_RECOMMENDED: &str = "(recommended)";

/// Tag appended to a ghost default hint while the default is visible.
pub const TAG_DEFAULT: &str = "[default]";

/// Tag appended to a ghost hint while the hint is visible.
pub const TAG_HINT: &str = "[hint]";

/// Canonical status badge for a passing check or action.
pub const BADGE_PASS: &str = "[PASS]";

/// Canonical status badge for a warning.
pub const BADGE_WARN: &str = "[WARN]";

/// Canonical status badge for a failure.
pub const BADGE_FAIL: &str = "[FAIL]";

/// Canonical status badge for a skipped check or action.
pub const BADGE_SKIP: &str = "[SKIP]";

/// Width of a horizontal banner rule, in columns.
pub const RULE_WIDTH: usize = 75;

/// Returns a horizontal banner rule built from `RULE` characters.
#[must_use]
pub fn rule(width: usize) -> String {
    RULE.to_string().repeat(width)
}
