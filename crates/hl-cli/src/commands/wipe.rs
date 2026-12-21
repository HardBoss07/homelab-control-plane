//! `hl-cli wipe` command wiring and root guard.

use anyhow::{Result, bail};
use hl_core::PathLayout;

use crate::prompts::Prompt;
use crate::wipe::{self, SystemHost, WipeOptions};

/// Runs the wipe command. `--dry-run` never mutates the host and needs no root.
pub fn run(layout: &PathLayout, prompt: &mut dyn Prompt, options: WipeOptions) -> Result<()> {
    if !options.dry_run && !effective_uid_is_root() {
        return Err(wipe::WipeError::RootRequired.into());
    }

    let mut host = SystemHost::new(layout.root().to_path_buf());
    let report = wipe::run(layout, prompt, options, &mut host)?;
    if !report.failures.is_empty() {
        bail!(
            "wipe finished with {} failure(s); review the messages above and re-run",
            report.failures.len()
        );
    }
    Ok(())
}

/// Reads the effective uid from `/proc/self/status` without a subprocess.
fn effective_uid_is_root() -> bool {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("Uid:"))
                .map(str::to_owned)
        })
        .is_some_and(|line| line.split_whitespace().nth(2).is_some_and(|uid| uid == "0"))
}
