//! Interactive and bounded waits for the post-activation service gate.

use anyhow::{Result, bail};

use crate::prompts::Prompt;

use super::services_ready;

/// Lets the operator retry the service check until the gate is satisfied.
pub(super) fn verify_interactive(prompt: &mut dyn Prompt) -> Result<()> {
    let options = vec![
        "Verify services are running now".to_owned(),
        "Finish without starting services".to_owned(),
    ];
    loop {
        if prompt.select("Service activation", &options)? == 1 {
            return Ok(());
        }
        if services_ready() {
            prompt.message("homelab-d and core ingress services are active.")?;
            return Ok(());
        }
        prompt.message("Services are not active yet. Finish activation and try again.")?;
    }
}

/// Waits up to thirty seconds for the daemon and core ingress containers.
pub(super) fn verify_services() -> Result<()> {
    for _ in 0..15 {
        if services_ready() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    bail!("homelab-d or core ingress containers did not become active")
}
