use std::net::Ipv4Addr;
use std::str::FromStr;

use hl_core::{
    TAILSCALE_CIDR, TAILSCALE_FIRST_OCTET, TAILSCALE_SECOND_OCTET_MAX, TAILSCALE_SECOND_OCTET_MIN,
};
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
        (WizardStep::NodeIdentity, WizardEvent::NodeIdentity { name }) => {
            data.node_name = Some(require_node_name(&name)?);
        }
        (WizardStep::RootDomain, WizardEvent::RootDomain { domain }) => {
            data.root_domain = Some(require_domain(&domain)?);
        }
        (WizardStep::TailscaleIp, WizardEvent::TailscaleIp { ip }) => {
            data.tailscale_ip = Some(require_tailscale_ip(&ip)?);
        }
        (WizardStep::TotpEnrollment, WizardEvent::TotpEnrollment { seed }) => {
            if seed.len() < MIN_TOTP_SEED_BYTES {
                return Err(WizardError::Validation(format!(
                    "TOTP seed must contain at least {MIN_TOTP_SEED_BYTES} bytes"
                )));
            }
            data.totp_seed = Some(Zeroizing::new(seed));
        }
        (
            WizardStep::AdminCredentials,
            WizardEvent::AdminCredentials {
                secrets,
                restic_repository,
            },
        ) => {
            data.admin_secrets = wrap_secrets(secrets);
            data.restic_repository = restic_repository
                .map(|repository| repository.trim().to_owned())
                .filter(|repository| !repository.is_empty());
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
