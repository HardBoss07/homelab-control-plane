use std::collections::BTreeMap;

use anyhow::Result;
use hl_core::TAILSCALE_CIDR;
use hl_secrets::TotpSeed;
use hl_wizard::{WizardEvent, WizardStep};

use crate::prompts::Prompt;
use crate::wizard::{TOTP_ACCOUNT, TOTP_ISSUER};

/// Converts the current init step into a wizard event after prompting the user.
pub fn next_event(step: WizardStep, prompt: &mut dyn Prompt) -> Result<WizardEvent> {
    let event = match step {
        WizardStep::NodeIdentity => WizardEvent::NodeIdentity {
            name: prompt.text("Node name", None)?,
        },
        WizardStep::RootDomain => WizardEvent::RootDomain {
            domain: prompt.text("Root domain (for example example.com)", None)?,
        },
        WizardStep::TailscaleIp => WizardEvent::TailscaleIp {
            ip: prompt.text(&format!("Tailscale IPv4 address ({TAILSCALE_CIDR})"), None)?,
        },
        WizardStep::TotpEnrollment => {
            let seed = TotpSeed::generate();
            prompt.message(&seed.qr_ascii(TOTP_ISSUER, TOTP_ACCOUNT)?)?;
            prompt.message("Scan the QR code with an authenticator, then confirm enrollment.")?;
            if !prompt.confirm("TOTP enrollment scanned?")? {
                anyhow::bail!("TOTP enrollment must be completed before continuing");
            }
            WizardEvent::TotpEnrollment {
                seed: seed.secret_bytes().to_vec(),
            }
        }
        WizardStep::AdminCredentials => {
            let repository = prompt.text("Restic repository (blank to disable backups)", None)?;
            let repository = repository.trim();
            let mut secrets = BTreeMap::new();
            if repository.is_empty() {
                return Ok(WizardEvent::AdminCredentials {
                    secrets,
                    restic_repository: None,
                });
            }
            let password = prompt.password("Restic repository password")?;
            secrets.insert("RESTIC_PASSWORD".to_owned(), password.to_string());
            return Ok(WizardEvent::AdminCredentials {
                secrets,
                restic_repository: Some(repository.to_owned()),
            });
        }
        other => anyhow::bail!(
            "step {} does not belong to node initialization",
            other.label()
        ),
    };
    Ok(event)
}
