//! Policy coverage for new terminal tokens, stream gates, and plain rejection lines.

use hl_cli::commands::apply::format_metric;
use hl_cli::prompts::rejection_line;
use hl_core::terminal_config::{
    BADGE_FAIL, BADGE_PASS, BADGE_SKIP, BADGE_WARN, CURSOR, Role, TAG_DEFAULT, TAG_HINT,
    TAG_RECOMMENDED, color_enabled, ghost_terminal, paint, stderr_color_enabled,
};
use hl_docker::ContainerMetrics;

#[test]
fn new_glyph_tags_and_badges_are_canonical() {
    assert_eq!(CURSOR, '\u{203A}');
    assert_eq!(TAG_DEFAULT, "[default]");
    assert_eq!(TAG_HINT, "[hint]");
    assert_eq!(TAG_RECOMMENDED, "(recommended)");
    assert_eq!(BADGE_PASS, "[PASS]");
    assert_eq!(BADGE_WARN, "[WARN]");
    assert_eq!(BADGE_FAIL, "[FAIL]");
    assert_eq!(BADGE_SKIP, "[SKIP]");
    assert!((CURSOR as u32) <= 0xFFFF);
}

#[test]
fn stderr_color_gate_requires_stderr_terminal_and_policy() {
    if let Some(case) = std::env::var_os("HL_TEST_STDERR_CASE") {
        let case = case.to_string_lossy();
        if case == "piped" {
            assert!(color_enabled(false));
            assert!(!stderr_color_enabled(false));
            assert!(!ghost_terminal());
        } else if case == "no_color" {
            assert!(!color_enabled(false));
            assert!(!stderr_color_enabled(false));
        } else if case == "empty_no_color" {
            assert!(color_enabled(false));
            assert!(!stderr_color_enabled(false));
        } else if case == "dumb" {
            assert!(!color_enabled(false));
            assert!(!stderr_color_enabled(false));
        } else {
            assert!(case.is_empty(), "unknown stderr color case {case}");
        }
        return;
    }
    assert!(!stderr_color_enabled(true));
    let test = "terminal_config_policy::stderr_color_gate_requires_stderr_terminal_and_policy";
    let cases: [(&str, &[(&str, &str)]); 4] = [
        (
            "piped",
            &[("TERM", "xterm-256color"), ("HL_TEST_STDERR_CASE", "piped")],
        ),
        (
            "no_color",
            &[
                ("NO_COLOR", "1"),
                ("TERM", "xterm-256color"),
                ("HL_TEST_STDERR_CASE", "no_color"),
            ],
        ),
        (
            "empty_no_color",
            &[
                ("NO_COLOR", ""),
                ("TERM", "xterm-256color"),
                ("HL_TEST_STDERR_CASE", "empty_no_color"),
            ],
        ),
        ("dumb", &[("TERM", "dumb"), ("HL_TEST_STDERR_CASE", "dumb")]),
    ];
    for (case, envs) in cases {
        let mut command =
            std::process::Command::new(std::env::current_exe().expect("test executable path"));
        command.args(["--exact", test]).env_remove("NO_COLOR");
        for (key, value) in envs {
            command.env(key, value);
        }
        let output = command.output().expect("child test process");
        assert!(
            output.status.success(),
            "child {case} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn rejection_line_is_plain_when_stdout_is_piped() {
    if std::env::var_os("HL_TEST_PIPED_REJECTION_CASE").is_some() {
        let line = rejection_line("value is required");
        assert_eq!(line, "\u{2717} value is required");
        assert!(!line.contains('\u{1b}'));
        assert!(!line.contains('\u{2502}'));
        return;
    }
    let test = "terminal_config_policy::rejection_line_is_plain_when_stdout_is_piped";
    let output = std::process::Command::new(std::env::current_exe().expect("test executable path"))
        .args(["--exact", test])
        .env_remove("NO_COLOR")
        .env("HL_TEST_PIPED_REJECTION_CASE", "1")
        .output()
        .expect("child test process");
    assert!(
        output.status.success(),
        "child failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn rejection_line_drops_rail_when_columns_is_set_but_stdout_is_piped() {
    if std::env::var_os("HL_TEST_PIPED_COLUMNS_CASE").is_some() {
        let line = rejection_line("value is required");
        assert_eq!(line, "\u{2717} value is required");
        assert!(!line.contains('\u{1b}'));
        assert!(!line.contains('\u{2502}'));
        return;
    }
    let test =
        "terminal_config_policy::rejection_line_drops_rail_when_columns_is_set_but_stdout_is_piped";
    let output = std::process::Command::new(std::env::current_exe().expect("test executable path"))
        .args(["--exact", test])
        .env_remove("NO_COLOR")
        .env("COLUMNS", "80")
        .env("TERM", "xterm-256color")
        .env("HL_TEST_PIPED_COLUMNS_CASE", "1")
        .output()
        .expect("child test process");
    assert!(
        output.status.success(),
        "child failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn paint_keeps_ghost_modifier_when_color_is_off() {
    assert_eq!(
        paint(Role::Ghost, "nextcloud", false),
        "\u{1b}[2;3mnextcloud\u{1b}[0m"
    );
    assert_eq!(paint(Role::Warn, BADGE_WARN, false), "[WARN]");
}

#[test]
fn piped_metric_rendering_has_no_ansi_escapes() {
    if std::env::var_os("HL_TEST_PIPED_METRIC_CASE").is_some() {
        let metric = ContainerMetrics {
            id: "id".to_owned(),
            name: "web".to_owned(),
            status: "exited".to_owned(),
            health: Some("unhealthy".to_owned()),
            image: None,
            image_digest: None,
            started_at: None,
            exit_code: Some(137),
            cpu_percent: 0.0,
            memory_bytes: 0,
        };
        let rendered = format_metric(&metric);
        assert!(rendered.contains("exited (137) FAILED"), "{rendered}");
        assert!(rendered.contains("health=unhealthy"), "{rendered}");
        assert!(!rendered.contains('\u{1b}'), "{rendered}");
        return;
    }
    let test = "terminal_config_policy::piped_metric_rendering_has_no_ansi_escapes";
    let output = std::process::Command::new(std::env::current_exe().expect("test executable path"))
        .args(["--exact", test])
        .env_remove("NO_COLOR")
        .env("HL_TEST_PIPED_METRIC_CASE", "1")
        .output()
        .expect("child test process");
    assert!(
        output.status.success(),
        "child failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}
