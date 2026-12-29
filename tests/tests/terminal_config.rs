//! Coverage for the shared `hl_core::terminal_config` token module.
//!
//! These tests pin the glyph code points, color role mappings, palette
//! values, display policy branches, and timing constants so a stray edit to
//! the single source of truth is caught immediately.

use hl_core::terminal_config::{
    BOX_EMPTY, BOX_FULL, CHECK, CONNECTOR, CROSS, EVENT_POLL_MS, MARK_ADDED, MARK_CHANGED,
    MARK_REMOVED, MASK, MIN_RAIL_COLUMNS, PROMPT, RESET, RESIZE_DEBOUNCE_MS, RULE, RULE_WIDTH,
    Role, SEVERITY_DEBUG, SEVERITY_ERROR, SEVERITY_INFO, SEVERITY_TRACE, SEVERITY_WARN,
    STACK_PALETTE, TIMESTAMP_COLOR, color_enabled, paint, rail_enabled, rule, sgr_code,
    stack_palette, stdout_color_enabled,
};

#[test]
fn glyphs_are_bmp_and_stable() {
    assert_eq!(CHECK, '\u{2713}');
    assert_eq!(CROSS, '\u{2717}');
    assert_eq!(BOX_FULL, '\u{25A0}');
    assert_eq!(BOX_EMPTY, '\u{25A1}');
    assert_eq!(CONNECTOR, '\u{2502}');
    assert_eq!(PROMPT, '?');
    assert_eq!(MASK, '\u{2022}');
    assert_eq!(RULE, '=');
    assert_eq!(MARK_ADDED, '+');
    assert_eq!(MARK_CHANGED, '~');
    assert_eq!(MARK_REMOVED, '-');
    // Every glyph is Basic Multilingual Plane, so no emoji or wide characters.
    for glyph in [
        CHECK,
        CROSS,
        BOX_FULL,
        BOX_EMPTY,
        CONNECTOR,
        PROMPT,
        MASK,
        RULE,
        MARK_ADDED,
        MARK_CHANGED,
        MARK_REMOVED,
    ] {
        assert!(
            (glyph as u32) <= 0xFFFF,
            "glyph {glyph:?} must stay in the BMP"
        );
    }
}

#[test]
fn rule_builds_a_banner_of_the_requested_width() {
    assert_eq!(RULE_WIDTH, 75);
    assert_eq!(rule(RULE_WIDTH).len(), RULE_WIDTH);
    assert_eq!(rule(10), "==========");
    assert_eq!(rule(0), "");
}

#[test]
fn roles_map_to_expected_sgr_and_ansi_colors() {
    assert_eq!(Role::Ok.sgr(), "\x1b[32m");
    assert_eq!(Role::Warn.sgr(), "\x1b[33m");
    assert_eq!(Role::Fail.sgr(), "\x1b[31m");
    assert_eq!(Role::Info.sgr(), "\x1b[36m");
    assert_eq!(Role::Muted.sgr(), "\x1b[90m");
    assert_eq!(Role::Accent.sgr(), "\x1b[35m");
    assert_eq!(Role::Ghost.sgr(), "\x1b[2;3m");
    assert_eq!(Role::Rail.sgr(), "\x1b[38;5;242m");

    assert_eq!(Role::Ok.ansi_color(), 32);
    assert_eq!(Role::Warn.ansi_color(), 33);
    assert_eq!(Role::Fail.ansi_color(), 31);
    assert_eq!(Role::Info.ansi_color(), 36);
    assert_eq!(Role::Muted.ansi_color(), 90);
    assert_eq!(Role::Accent.ansi_color(), 35);
    assert_eq!(Role::Ghost.ansi_color(), 90);
    assert_eq!(Role::Rail.ansi_color(), 90);
    assert_eq!(Role::Rail.sgr_for(true), "\x1b[38;5;242m");
    assert_eq!(Role::Rail.sgr_for(false), "\x1b[90m");
    assert_eq!(Role::Ok.sgr_for(false), "\x1b[32m");
}

#[test]
fn plain_sgr_keeps_only_the_ghost_modifier() {
    assert_eq!(Role::Ghost.plain_sgr(), "\x1b[2;3m");
    assert_eq!(Role::Ok.plain_sgr(), "");
    assert_eq!(Role::Warn.plain_sgr(), "");
    assert_eq!(Role::Fail.plain_sgr(), "");
    assert_eq!(Role::Info.plain_sgr(), "");
    assert_eq!(Role::Muted.plain_sgr(), "");
    assert_eq!(Role::Accent.plain_sgr(), "");
    assert_eq!(Role::Rail.plain_sgr(), "");
}

#[test]
fn paint_honors_the_color_policy() {
    // Colors enabled: the full role SGR plus a reset.
    assert_eq!(paint(Role::Ok, "done", true), "\x1b[32mdone\x1b[0m");
    assert_eq!(paint(Role::Fail, "stopped", true), "\x1b[31mstopped\x1b[0m");
    // Colors disabled: color roles collapse to plain text.
    assert_eq!(paint(Role::Ok, "done", false), "done");
    assert_eq!(paint(Role::Rail, "rail", false), "rail");
    // Ghost keeps its dim and italic modifier even with colors off.
    assert_eq!(
        paint(Role::Ghost, "nextcloud", false),
        "\x1b[2;3mnextcloud\x1b[0m"
    );
    assert_eq!(
        paint(Role::Ghost, "nextcloud", true),
        "\x1b[2;3mnextcloud\x1b[0m"
    );
}

#[test]
fn stack_palette_is_deterministic_and_wraps() {
    assert_eq!(STACK_PALETTE.len(), 12);
    assert_eq!(stack_palette(0), 31);
    assert_eq!(stack_palette(11), 96);
    assert_eq!(stack_palette(12), 31);
    assert_eq!(stack_palette(13), 32);
    assert_eq!(stack_palette(16), 35);
    assert_eq!(stack_palette(23), 96);
}

#[test]
fn severity_and_timestamp_codes_are_fixed() {
    assert_eq!(SEVERITY_TRACE, 90);
    assert_eq!(SEVERITY_DEBUG, 36);
    assert_eq!(SEVERITY_INFO, 32);
    assert_eq!(SEVERITY_WARN, 33);
    assert_eq!(SEVERITY_ERROR, 31);
    assert_eq!(TIMESTAMP_COLOR, 90);
    assert_eq!(RESET, "\x1b[0m");
    assert_eq!(sgr_code(32), "\x1b[32m");
    assert_eq!(sgr_code(90), "\x1b[90m");
}

#[test]
fn timing_constants_are_stable() {
    assert_eq!(EVENT_POLL_MS, 250);
    assert_eq!(RESIZE_DEBOUNCE_MS, 120);
}

// `std::env::set_var` is unsafe in edition 2024 and not thread safe, so the
// environment dependent branches are exercised by re-executing this test as a
// child process with a controlled environment, matching the pattern used in
// tests/tests/web_console/doctor.rs.

fn run_child(test: &str, envs: &[(&str, &str)]) {
    let executable = std::env::current_exe().expect("test executable path");
    let mut command = std::process::Command::new(executable);
    command.args(["--exact", test]).env_remove("NO_COLOR");
    for (key, value) in envs {
        command.env(key, value);
    }
    let output = command
        .output()
        .expect("failed to re-execute the test child");
    assert!(
        output.status.success(),
        "child failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn color_enabled_drops_colors_when_no_color_is_set() {
    if std::env::var_os("HL_TEST_NO_COLOR").is_some() {
        assert!(std::env::var_os("NO_COLOR").is_some());
        assert!(!color_enabled(false));
        return;
    }
    run_child(
        "color_enabled_drops_colors_when_no_color_is_set",
        &[
            ("NO_COLOR", "1"),
            ("TERM", "xterm-256color"),
            ("HL_TEST_NO_COLOR", "1"),
        ],
    );
}

#[test]
fn color_enabled_treats_empty_no_color_as_unset() {
    if std::env::var_os("HL_TEST_EMPTY_NO_COLOR").is_some() {
        assert_eq!(
            std::env::var_os("NO_COLOR"),
            Some(std::ffi::OsString::from(""))
        );
        assert!(color_enabled(false));
        return;
    }
    run_child(
        "color_enabled_treats_empty_no_color_as_unset",
        &[
            ("NO_COLOR", ""),
            ("TERM", "xterm-256color"),
            ("HL_TEST_EMPTY_NO_COLOR", "1"),
        ],
    );
}

#[test]
fn stdout_color_enabled_requires_a_terminal() {
    assert!(!stdout_color_enabled(true));
    if std::env::var_os("HL_TEST_PIPED_STDOUT").is_some() {
        assert!(!stdout_color_enabled(false));
        return;
    }
    run_child(
        "stdout_color_enabled_requires_a_terminal",
        &[("TERM", "xterm-256color"), ("HL_TEST_PIPED_STDOUT", "1")],
    );
}

#[test]
fn policy_helpers_reject_disabled_rail_and_narrow_width() {
    assert!(!color_enabled(true));
    assert_eq!(MIN_RAIL_COLUMNS, 60);
    assert!(!rail_enabled(Some(59)));
    assert_eq!(rail_enabled(Some(60)), stdout_color_enabled(false));
    assert_eq!(rail_enabled(None), stdout_color_enabled(false));
}

#[test]
fn color_enabled_drops_colors_when_term_is_dumb() {
    if std::env::var_os("HL_TEST_DUMB_TERM").is_some() {
        assert_eq!(std::env::var_os("NO_COLOR"), None);
        assert_eq!(std::env::var("TERM").ok().as_deref(), Some("dumb"));
        assert!(!color_enabled(false));
        return;
    }
    run_child(
        "color_enabled_drops_colors_when_term_is_dumb",
        &[("TERM", "dumb"), ("HL_TEST_DUMB_TERM", "1")],
    );
}

#[test]
fn color_enabled_when_colors_are_allowed() {
    if std::env::var_os("HL_TEST_COLOR_ALLOWED").is_some() {
        assert_eq!(std::env::var_os("NO_COLOR"), None);
        assert_ne!(std::env::var("TERM").ok().as_deref(), Some("dumb"));
        assert!(color_enabled(false));
        return;
    }
    run_child(
        "color_enabled_when_colors_are_allowed",
        &[("TERM", "xterm-256color"), ("HL_TEST_COLOR_ALLOWED", "1")],
    );
}
