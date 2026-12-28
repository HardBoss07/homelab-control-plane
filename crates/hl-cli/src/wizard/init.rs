use std::collections::BTreeMap;

use anyhow::Result;
use hl_core::{GITHUB_WEBHOOK_SECRET_KEY, PathLayout, TAILSCALE_CIDR, WEB_API_TOKEN_KEY};
use hl_secrets::TotpSeed;
use hl_wizard::{NodeInitData, WizardEvent, WizardStep};

use crate::host_checks::{HostStatus, auto_install, is_root, sudo_command};
use crate::prompts::Prompt;
use crate::wizard::TOTP_ACCOUNT;

/// Converts the current init step into a wizard event after prompting the user.
pub async fn next_event(
    step: WizardStep,
    prompt: &mut dyn Prompt,
    layout: &PathLayout,
    data: &NodeInitData,
    allow_external_restic: bool,
) -> Result<WizardEvent> {
    let event = match step {
        WizardStep::HostPrerequisites => {
            let verified = verify_prerequisites(prompt)?;
            crate::firewall::offer_rules(prompt)?;
            crate::rmem::offer_buffer_tuning(prompt)?;
            WizardEvent::HostPrerequisitesVerified { verified }
        }
        WizardStep::MasterKeyBackup => {
            let identity = crate::identity::load_identity(layout)?;
            // Gate 1: the secret key, shown first with its QR and a storage
            // warning. A declined confirm aborts before the recipient is
            // printed, so the flow never leaks half of the backup material.
            prompt.message(&format!(
                "Master age secret key: {}",
                identity.secret_key().as_str()
            ))?;
            prompt.message(&identity.qr_ascii()?)?;
            prompt.message(
                "Store the key or scan the QR code into a password manager (Bitwarden, 1Password, KeePassXC, Apple Passwords) or an offline safe.",
            )?;
            if !prompt.confirm("Have you saved the master age secret key in a safe place?")? {
                anyhow::bail!("master age secret key must be saved before continuing");
            }
            // Gate 2: the public recipient as text and QR, confirmed the
            // same way. Both gates must pass for the step to advance.
            prompt.message(&format!(
                "Master age public recipient: {}",
                identity.recipient_string()
            ))?;
            prompt.message(&identity.recipient_qr_ascii()?)?;
            if !prompt.confirm("Have you saved the public recipient for vault encryption?")? {
                anyhow::bail!("public recipient must be saved before continuing");
            }
            WizardEvent::MasterKeyConfirmed { confirmed: true }
        }
        WizardStep::NodeIdentity => WizardEvent::NodeIdentity {
            name: prompt.text("Node name (for example node-01)", None)?,
        },
        WizardStep::RootDomain => WizardEvent::RootDomain {
            domain: prompt.text("Root domain (for example example.com)", None)?,
        },
        WizardStep::TailscaleIp => WizardEvent::TailscaleIp {
            ip: prompt.text(
                &format!("Tailscale IPv4 ({TAILSCALE_CIDR}, for example 100.64.0.10)"),
                None,
            )?,
        },
        WizardStep::CloudflareSetup => {
            let secrets = super::tunnel::collect_cloudflare(prompt).await?;
            WizardEvent::CloudflareCredentials {
                secrets,
                verified: true,
            }
        }
        WizardStep::TunnelSetup => super::tunnel::configure_tunnel(prompt, data).await?,
        WizardStep::TotpEnrollment => {
            let seed = TotpSeed::generate();
            let issuer = hl_secrets::canonical_totp_issuer(data.node_name.as_deref());
            prompt.message(&seed.qr_ascii(issuer, TOTP_ACCOUNT)?)?;
            prompt.message(&seed.uri(issuer, TOTP_ACCOUNT)?)?;
            if !prompt
                .confirm("Yes, I have scanned and saved the TOTP seed in my authenticator app")?
            {
                anyhow::bail!("TOTP enrollment must be completed before continuing");
            }
            loop {
                let code = prompt.text("Current 6-digit TOTP code (for example 123456)", None)?;
                let unix_time = crate::util::now_unix();
                match seed.verify_code(issuer, TOTP_ACCOUNT, &code, unix_time) {
                    Ok(()) => {
                        return Ok(WizardEvent::TotpEnrollment {
                            seed: seed.secret_bytes().to_vec(),
                            verification_code: code,
                            unix_time,
                        });
                    }
                    Err(error) => prompt.message(&format!("Code rejected: {error}. Try again."))?,
                }
            }
        }
        WizardStep::AdminCredentials => {
            let token = hl_wizard::generate_secret(32);
            prompt.message(&format!(
                "Web API token ({WEB_API_TOKEN_KEY}) (shown once, store it now): {token}"
            ))?;
            if !prompt.confirm(&format!(
                "Have you saved the web API token ({WEB_API_TOKEN_KEY}) to your password manager?"
            ))? {
                anyhow::bail!("save {WEB_API_TOKEN_KEY} before continuing");
            }
            let mut secrets = BTreeMap::new();
            secrets.insert(WEB_API_TOKEN_KEY.to_owned(), token);
            let webhook_secret = hl_wizard::generate_secret(32);
            prompt.message(&format!(
                "GitHub webhook secret ({GITHUB_WEBHOOK_SECRET_KEY}) (shown once, store it now): {webhook_secret}"
            ))?;
            if !prompt.confirm(&format!(
                "Have you saved the webhook secret ({GITHUB_WEBHOOK_SECRET_KEY}) to your password manager?"
            ))? {
                anyhow::bail!("save {GITHUB_WEBHOOK_SECRET_KEY} before continuing");
            }
            secrets.insert(GITHUB_WEBHOOK_SECRET_KEY.to_owned(), webhook_secret);

            let repository = crate::commands::init::prompt_restic_repository(
                layout,
                prompt,
                allow_external_restic,
            )?;
            if repository.is_empty() {
                return Ok(WizardEvent::AdminCredentials {
                    secrets,
                    restic_repository: None,
                });
            }
            crate::firewall::prepare_restic(prompt, &repository)?;
            let password = crate::commands::init::confirm_restic_password(prompt)?;
            crate::commands::init::init_restic_repo(prompt, &repository, &password)?;
            secrets.insert("RESTIC_PASSWORD".to_owned(), password.to_string());
            return Ok(WizardEvent::AdminCredentials {
                secrets,
                restic_repository: Some(repository),
            });
        }
        WizardStep::AccessEmails => {
            prompt.message(
                "Cloudflare Access allows these emails to reach control.<domain>. \
                 Example: admin@example.com, ops@example.com.",
            )?;
            let emails = loop {
                let input = prompt.text(
                    "Operator emails (comma-separated; blank denies access)",
                    None,
                )?;
                let mut parsed = Vec::new();
                let mut rejected: Option<(String, String)> = None;
                for email in input.split(',') {
                    let email = email.trim();
                    if email.is_empty() {
                        continue;
                    }
                    match hl_core::validation::validate_email(email) {
                        Ok(()) => parsed.push(email.to_owned()),
                        Err(error) => {
                            rejected = Some((email.to_owned(), error.to_string()));
                            break;
                        }
                    }
                }
                if let Some((email, error)) = rejected {
                    prompt.message(&format!("Invalid email '{email}': {error}. Try again."))?;
                    continue;
                }
                if parsed.is_empty() {
                    prompt.message(
                        "No emails provided. An empty list fails closed: Cloudflare \
                         Access creates no policy and denies every request to \
                         control.<domain> until emails are configured.",
                    )?;
                    if prompt.confirm(
                        "Continue with no emails? control.<domain> will deny all requests.",
                    )? {
                        break Vec::new();
                    }
                    continue;
                }
                break parsed;
            };
            WizardEvent::AccessEmails { emails }
        }
        other => anyhow::bail!(
            "step {} does not belong to node initialization",
            other.label()
        ),
    };
    Ok(event)
}

fn verify_prerequisites(prompt: &mut dyn Prompt) -> Result<bool> {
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
    for (label, command) in status.missing() {
        let command = if with_sudo {
            sudo_command(&command)
        } else {
            command
        };
        prompt.message(&format!("[MISSING] {label}: {command}"))?;
    }
    Ok(())
}
