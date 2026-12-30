use anyhow::Result;
use hl_core::terminal_config::{BADGE_FAIL, Role, paint, stdout_color_enabled};

use crate::host_checks::{HostStatus, auto_install, is_root, sudo_command};
use crate::prompts::Prompt;

pub(super) fn verify_prerequisites(prompt: &mut dyn Prompt) -> Result<bool> {
    let mut status = HostStatus::probe();
    if status.all_ready() {
        prompt.message("Host prerequisites are already satisfied.")?;
        return Ok(true);
    }
    if is_root() {
        report_missing(prompt, &status, false)?;
        if prompt.confirm(
            "Automatically install/update missing prerequisites and configure the homelab user?",
        )? {
            auto_install(&status, prompt)?;
            status = HostStatus::probe();
        }
    }
    while !status.all_ready() {
        report_missing(prompt, &status, true)?;
        let options = vec![
            "Re-check prerequisites now".to_owned(),
            "Abort setup".to_owned(),
        ];
        let choice = prompt.select("Host prerequisites", &options)?;
        if choice == 1 {
            anyhow::bail!("host prerequisites must be satisfied before continuing");
        }
        status = HostStatus::probe();
    }
    Ok(true)
}

fn report_missing(prompt: &mut dyn Prompt, status: &HostStatus, with_sudo: bool) -> Result<()> {
    let badge = paint(Role::Fail, BADGE_FAIL, stdout_color_enabled(false));
    for (label, command) in status.missing() {
        let command = if with_sudo {
            sudo_command(&command)
        } else {
            command
        };
        prompt.message(&format!("{badge} {label}: {command}"))?;
    }
    Ok(())
}
