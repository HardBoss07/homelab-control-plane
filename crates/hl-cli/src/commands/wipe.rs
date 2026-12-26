//! `hl-cli wipe` command wiring and root guard.

use anyhow::{Result, bail};
use hl_core::{PathLayout, process_is_root};

use crate::prompts::Prompt;
use crate::wipe::{self, SystemHost, WipeOptions};

/// Runs the wipe command. `--dry-run` never mutates the host and needs no root.
pub async fn run(layout: &PathLayout, prompt: &mut dyn Prompt, options: WipeOptions) -> Result<()> {
    if !options.dry_run && !process_is_root() {
        return Err(wipe::WipeError::RootRequired.into());
    }

    let mut host = SystemHost::new(layout.root().to_path_buf());
    let report = wipe::run(layout, prompt, options, &mut host).await?;
    if !report.failures.is_empty() {
        bail!(
            "wipe finished with {} failure(s); review the messages above and re-run",
            report.failures.len()
        );
    }
    Ok(())
}
