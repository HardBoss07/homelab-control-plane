//! Shell quoting and Restic host preparation command builders.
//!
//! These helpers are shared by `hl-cli`, `homelab-d`, and `hl-docker` so
//! every surface produces identical shell commands for the same input. The
//! quoting strategy is an allowlist: values made only of safe ASCII
//! characters pass through unquoted, and every other value is wrapped in
//! single quotes with embedded single quotes escaped.

use crate::constants::HOMELAB_USER;

/// Quotes `value` for safe interpolation into a POSIX shell command.
///
/// Values that consist only of safe ASCII (alphanumerics, `/`, `.`, `_`,
/// `-`) are returned unquoted. Every other value is wrapped in single
/// quotes and each embedded single quote is escaped as `'\''`.
#[must_use]
pub fn shell_quote(value: &str) -> String {
    let safe = !value.is_empty()
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "/._-".contains(character));
    if safe {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

/// Builds the host commands that create and chown a Restic repository
/// directory. Both commands quote the path through `shell_quote` and target
/// the `HOMELAB_USER` service account.
#[must_use]
pub fn restic_prepare_commands(path: &str) -> Vec<String> {
    let quoted = shell_quote(path);
    vec![
        format!("install -d -m 0700 {quoted}"),
        format!("chown {HOMELAB_USER}:{HOMELAB_USER} {quoted}"),
    ]
}
