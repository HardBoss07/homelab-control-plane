use std::collections::BTreeMap;

use anyhow::Result;
use hl_inspect::{InspectedSource, ServiceInfo, SourceStrategy};
use hl_wizard::{WizardEvent, WizardSession};
use zeroize::Zeroizing;

pub fn cloudflare_secrets() -> BTreeMap<String, String> {
    BTreeMap::from([
        ("CF_API_TOKEN".to_owned(), "token".to_owned()),
        ("CF_ACCOUNT_ID".to_owned(), "account".to_owned()),
        ("CF_ZONE_ID".to_owned(), "zone".to_owned()),
        ("CF_TUNNEL_ID".to_owned(), "tunnel".to_owned()),
    ])
}

pub fn cloudflare_credentials_event() -> WizardEvent {
    WizardEvent::CloudflareCredentials {
        secrets: BTreeMap::from([
            ("CF_API_TOKEN".to_owned(), "token".to_owned()),
            ("CF_ACCOUNT_ID".to_owned(), "account".to_owned()),
            ("CF_ZONE_ID".to_owned(), "zone".to_owned()),
        ]),
        verified: true,
    }
}

pub fn tunnel_configured_event() -> WizardEvent {
    WizardEvent::TunnelConfigured {
        tunnel_id: "tunnel-123".to_owned(),
        credentials_json: Zeroizing::new(
            r#"{"AccountTag":"account","TunnelSecret":"secret","TunnelID":"tunnel-123"}"#
                .to_owned(),
        ),
    }
}

pub fn sample_inspected() -> InspectedSource {
    let mut source = InspectedSource::new(SourceStrategy::ComposeRepo);
    let mut web = ServiceInfo::new("web", Some("ghcr.io/example/web:1".to_owned()));
    web.ports = vec![8080];
    source.services.push(web);
    source
}

/// Returns an init session stopped at the final access-email step.
pub fn pending_init_session() -> Result<WizardSession> {
    let mut session = WizardSession::start_init("init-test", 1_700_000_000);
    session.apply_event(
        WizardEvent::HostPrerequisitesVerified { verified: true },
        None,
    )?;
    session.apply_event(WizardEvent::MasterKeyConfirmed { confirmed: true }, None)?;
    session.apply_event(
        WizardEvent::NodeIdentity {
            name: "node-01".to_owned(),
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::RootDomain {
            domain: "example.com".to_owned(),
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::TailscaleIp {
            ip: "100.64.0.10".to_owned(),
        },
        None,
    )?;
    session.apply_event(cloudflare_credentials_event(), None)?;
    session.apply_event(tunnel_configured_event(), None)?;
    session.apply_event(
        WizardEvent::TotpEnrollment {
            seed: vec![7_u8; 20],
            verification_code: hl_secrets::TotpSeed::from_slice(&[7_u8; 20])?.generate_code(
                hl_wizard::TOTP_ISSUER,
                hl_wizard::TOTP_ACCOUNT,
                1_700_000_000,
            )?,
            unix_time: 1_700_000_000,
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::AdminCredentials {
            secrets: BTreeMap::from([("RESTIC_PASSWORD".to_owned(), "pass".to_owned())]),
            restic_repository: Some("s3:https://example.com/bucket".to_owned()),
        },
        None,
    )?;
    Ok(session)
}

pub fn answered_init_session() -> Result<WizardSession> {
    let mut session = pending_init_session()?;
    session.apply_event(
        WizardEvent::AccessEmails {
            emails: vec!["ops@example.com".to_owned()],
        },
        None,
    )?;
    Ok(session)
}
