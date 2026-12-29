//! Root euid guard for `hl-cli add`. The euid check is injected, so these
//! tests run without root privileges.

use anyhow::Result;

use super::common::ScriptedPrompt;

#[test]
fn non_root_proceeds_without_warning() -> Result<()> {
    let mut prompt = ScriptedPrompt::new(Vec::new());
    hl_cli::commands::add::ensure_not_root(&mut prompt, false, || false)?;
    assert!(prompt.messages().is_empty());
    Ok(())
}

#[test]
fn root_is_refused_without_allow_root() -> Result<()> {
    let mut prompt = ScriptedPrompt::new(Vec::new());
    let error = hl_cli::commands::add::ensure_not_root(&mut prompt, false, || true)
        .err()
        .ok_or_else(|| anyhow::anyhow!("root must be refused without --allow-root"))?;
    assert!(prompt.messages().contains("sudo -u homelab hl-cli add"));
    assert!(error.to_string().contains("--allow-root"));
    Ok(())
}

#[test]
fn allow_root_proceeds_with_warning() -> Result<()> {
    let mut prompt = ScriptedPrompt::new(Vec::new());
    hl_cli::commands::add::ensure_not_root(&mut prompt, true, || true)?;
    assert!(prompt.messages().contains("sudo -u homelab hl-cli add"));
    Ok(())
}
