use std::net::Ipv4Addr;
use std::str::FromStr;

use hl_core::{
    DEFAULT_CF_ACCOUNT_ID_KEY, DEFAULT_CF_API_TOKEN_KEY, DEFAULT_CF_ZONE_ID_KEY,
    GITHUB_WEBHOOK_SECRET_KEY, TAILSCALE_CIDR, TAILSCALE_FIRST_OCTET, TAILSCALE_SECOND_OCTET_MAX,
    TAILSCALE_SECOND_OCTET_MIN, WEB_API_TOKEN_KEY,
};
use hl_secrets::TotpSeed;
use zeroize::Zeroizing;

use crate::data::{NodeInitData, wrap_secrets};
use crate::error::{WizardError, WizardResult};
use crate::events::{StepOutcome, WizardEvent};
use crate::steps::{INIT_NODE_STEPS, WizardStep};

const MIN_TOTP_SEED_BYTES: usize = 20;

pub fn apply(
    data: &mut NodeInitData,
    step: WizardStep,
    next_step: &mut usize,
    event: WizardEvent,
) -> WizardResult<StepOutcome> {
    match (step, event) {
        (WizardStep::HostPrerequisites, WizardEvent::HostPrerequisitesVerified { verified }) => {
            if !verified {
                return Err(WizardError::Validation(
                    "host prerequisites must be verified before continuing".into(),
                ));
            }
            data.prerequisites_verified = true;
        }
        (WizardStep::MasterKeyBackup, WizardEvent::MasterKeyConfirmed { confirmed }) => {
            if !confirmed {
                return Err(WizardError::Validation(
                    "master age key backup must be confirmed before continuing".into(),
                ));
            }
            data.master_key_confirmed = true;
        }
        (WizardStep::NodeIdentity, WizardEvent::NodeIdentity { name }) => {
            data.node_name = Some(require_node_name(&name)?);
        }
        (WizardStep::RootDomain, WizardEvent::RootDomain { domain }) => {
            data.root_domain = Some(require_domain(&domain)?);
        }
        (WizardStep::TailscaleIp, WizardEvent::TailscaleIp { ip }) => {
            data.tailscale_ip = Some(require_tailscale_ip(&ip)?);
        }
        (WizardStep::CloudflareSetup, WizardEvent::CloudflareCredentials { secrets, verified }) => {
            if !verified {
                return Err(WizardError::Validation(
                    "Cloudflare credentials must be verified before continuing".into(),
                ));
            }
            for key in [
                DEFAULT_CF_API_TOKEN_KEY,
                DEFAULT_CF_ACCOUNT_ID_KEY,
                DEFAULT_CF_ZONE_ID_KEY,
            ] {
                if secrets.get(key).is_none_or(|value| value.trim().is_empty()) {
                    return Err(WizardError::Validation(format!(
                        "missing Cloudflare credential {key}"
                    )));
                }
            }
            data.cloudflare_credentials = wrap_secrets(secrets);
        }
        (
            WizardStep::TunnelSetup,
            WizardEvent::TunnelConfigured {
                tunnel_id,
                credentials_json,
            },
        ) => {
            let tunnel_id = tunnel_id.trim();
            if tunnel_id.is_empty() {
                return Err(WizardError::Validation(
                    "Cloudflare Tunnel ID is required".into(),
                ));
            }
            let parsed: serde_json::Value = serde_json::from_str(&credentials_json)
                .map_err(|_| WizardError::Validation("tunnel credentials must be JSON".into()))?;
            for key in ["AccountTag", "TunnelSecret", "TunnelID"] {
                if parsed
                    .get(key)
                    .and_then(serde_json::Value::as_str)
                    .is_none_or(|value| value.trim().is_empty())
                {
                    return Err(WizardError::Validation(format!(
                        "tunnel credentials are missing {key}"
                    )));
                }
            }
            data.tunnel_id = Some(tunnel_id.to_owned());
            data.tunnel_credentials = Some(credentials_json);
        }
        (
            WizardStep::TotpEnrollment,
            WizardEvent::TotpEnrollment {
                seed,
                verification_code,
                unix_time,
            },
        ) => {
            if seed.len() < MIN_TOTP_SEED_BYTES {
                return Err(WizardError::Validation(format!(
                    "TOTP seed must contain at least {MIN_TOTP_SEED_BYTES} bytes"
                )));
            }
            let totp = TotpSeed::from_slice(&seed)?;
            totp.verify_code(
                crate::TOTP_ISSUER,
                crate::TOTP_ACCOUNT,
                &verification_code,
                unix_time,
            )
            .map_err(|error| {
                WizardError::Validation(format!("TOTP verification failed: {error}"))
            })?;
            data.totp_seed = Some(Zeroizing::new(seed));
        }
        (
            WizardStep::AdminCredentials,
            WizardEvent::AdminCredentials {
                secrets,
                restic_repository,
            },
        ) => {
            let mut secrets = secrets;
            for key in [WEB_API_TOKEN_KEY, GITHUB_WEBHOOK_SECRET_KEY] {
                if secrets.get(key).is_none_or(|value| value.trim().is_empty()) {
                    secrets.insert(key.to_owned(), crate::generate_secret(32));
                }
            }
            data.admin_secrets = wrap_secrets(secrets);
            data.restic_repository = match restic_repository {
                Some(repository) if !repository.trim().is_empty() => {
                    let trimmed = repository.trim().to_owned();
                    hl_core::validation::validate_restic_repository(&trimmed)
                        .map_err(|error| WizardError::Validation(error.to_string()))?;
                    Some(trimmed)
                }
                _ => None,
            };
        }
        (WizardStep::AccessEmails, WizardEvent::AccessEmails { emails }) => {
            for email in &emails {
                hl_core::validation::validate_email(email.trim())
                    .map_err(|error| WizardError::Validation(error.to_string()))?;
            }
            data.access_emails = emails.iter().map(|email| email.trim().to_owned()).collect();
        }
        (step, event) => {
            return Err(WizardError::InvalidTransition(format!(
                "event {} is not valid at step {}",
                event.kind_name(),
                step.label()
            )));
        }
    }

    *next_step += 1;
    Ok(StepOutcome::Advanced(
        INIT_NODE_STEPS.get(*next_step).copied(),
    ))
}

fn require_node_name(name: &str) -> WizardResult<String> {
    let trimmed = name.trim();
    let valid = !trimmed.is_empty()
        && trimmed
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'));
    if valid {
        Ok(trimmed.to_owned())
    } else {
        Err(WizardError::Validation(
            "node name must use ASCII letters, digits, '-' or '_'".into(),
        ))
    }
}

fn require_domain(domain: &str) -> WizardResult<String> {
    let trimmed = domain.trim().trim_end_matches('.').to_owned();
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) || !trimmed.contains('.') {
        return Err(WizardError::Validation(
            "root domain must be a dotted domain name".into(),
        ));
    }
    Ok(trimmed)
}

fn require_tailscale_ip(ip: &str) -> WizardResult<String> {
    let address = Ipv4Addr::from_str(ip.trim())
        .map_err(|_| WizardError::Validation("Tailscale IP must be IPv4".into()))?;
    let octets = address.octets();
    if octets[0] != TAILSCALE_FIRST_OCTET
        || !(TAILSCALE_SECOND_OCTET_MIN..=TAILSCALE_SECOND_OCTET_MAX).contains(&octets[1])
    {
        return Err(WizardError::Validation(format!(
            "Tailscale IP must be inside the {TAILSCALE_CIDR} range"
        )));
    }
    Ok(address.to_string())
}
