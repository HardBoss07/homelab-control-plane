//! Centralized coverage for the shared shell quoting and Restic host
//! preparation helpers in `hl_core::shell`. The quoting strategy is an
//! allowlist: safe ASCII passes through unquoted, and every other value is
//! single-quoted with embedded single quotes escaped.

use hl_core::{HOMELAB_USER, restic_prepare_commands, shell_quote};

#[test]
fn safe_ascii_passes_through_unquoted() {
    assert_eq!(shell_quote("/mnt/backups/restic"), "/mnt/backups/restic");
    assert_eq!(shell_quote("simple-name_v1.2"), "simple-name_v1.2");
    assert_eq!(shell_quote("abc123"), "abc123");
}

#[test]
fn empty_value_is_wrapped_in_quotes() {
    assert_eq!(shell_quote(""), "''");
}

#[test]
fn spaces_force_quoting() {
    assert_eq!(
        shell_quote("/mnt/backups/my repo"),
        "'/mnt/backups/my repo'"
    );
}

#[test]
fn metacharacters_force_quoting() {
    assert_eq!(shell_quote("a;b|c&d$e"), "'a;b|c&d$e'");
    assert_eq!(shell_quote("echo $(whoami)"), "'echo $(whoami)'");
}

#[test]
fn embedded_single_quotes_are_escaped() {
    assert_eq!(shell_quote("it's"), "'it'\\''s'");
    assert_eq!(shell_quote("'"), "''\\'''");
}

#[test]
fn restic_prepare_commands_targets_the_homelab_account() {
    let owner = format!("{HOMELAB_USER}:{HOMELAB_USER}");
    assert_eq!(
        restic_prepare_commands("/mnt/backups/restic"),
        vec![
            "install -d -m 0700 /mnt/backups/restic".to_owned(),
            format!("chown {owner} /mnt/backups/restic"),
        ]
    );
}

#[test]
fn restic_prepare_commands_quotes_an_unsafe_path() {
    let owner = format!("{HOMELAB_USER}:{HOMELAB_USER}");
    assert_eq!(
        restic_prepare_commands("/mnt/backups/it's"),
        vec![
            "install -d -m 0700 '/mnt/backups/it'\\''s'".to_owned(),
            format!("chown {owner} '/mnt/backups/it'\\''s'"),
        ]
    );
}
