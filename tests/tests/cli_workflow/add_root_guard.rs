//! Root euid guard for `hl-cli add`. The euid check is injected, so these
//! tests run without root privileges.

use super::common::ScriptedPrompt;

#[test]
fn non_root_proceeds_without_warning() {
    let mut prompt = ScriptedPrompt::new(Vec::new());
    hl_cli::commands::add::ensure_not_root(&mut prompt, false, || false).unwrap();
    assert!(prompt.messages().is_empty());
}

#[test]
fn root_is_refused_without_allow_root() {
    let mut prompt = ScriptedPrompt::new(Vec::new());
    let error = hl_cli::commands::add::ensure_not_root(&mut prompt, false, || true).unwrap_err();
    assert!(prompt.messages().contains("sudo -u homelab hl-cli add"));
    assert!(error.to_string().contains("--allow-root"));
}

#[test]
fn allow_root_proceeds_with_warning() {
    let mut prompt = ScriptedPrompt::new(Vec::new());
    hl_cli::commands::add::ensure_not_root(&mut prompt, true, || true).unwrap();
    assert!(prompt.messages().contains("sudo -u homelab hl-cli add"));
}
