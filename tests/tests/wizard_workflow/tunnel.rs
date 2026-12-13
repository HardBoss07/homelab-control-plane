use std::collections::BTreeMap;

use anyhow::Result;
use hl_wizard::{StepOutcome, WizardEvent, WizardSession, WizardStep};
use zeroize::Zeroizing;

fn reached_cloudflare_step() -> Result<WizardSession> {
    let mut session = WizardSession::start_init("tunnel-01", 1_700_000_000);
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
    Ok(session)
}

fn credentials_event() -> WizardEvent {
    WizardEvent::CloudflareCredentials {
        secrets: BTreeMap::from([
            ("CF_API_TOKEN".to_owned(), "token".to_owned()),
            ("CF_ACCOUNT_ID".to_owned(), "account".to_owned()),
            ("CF_ZONE_ID".to_owned(), "zone".to_owned()),
        ]),
        verified: true,
    }
}

#[test]
fn unverified_or_incomplete_cloudflare_credentials_are_rejected() -> Result<()> {
    let mut session = reached_cloudflare_step()?;
    assert_eq!(session.current_step(), Some(WizardStep::CloudflareSetup));

    let error = session
        .apply_event(
            WizardEvent::CloudflareCredentials {
                secrets: BTreeMap::new(),
                verified: false,
            },
            None,
        )
        .expect_err("unverified credentials must be rejected");
    assert!(matches!(error, hl_wizard::WizardError::Validation(_)));

    let error = session
        .apply_event(
            WizardEvent::CloudflareCredentials {
                secrets: BTreeMap::from([("CF_API_TOKEN".to_owned(), "token".to_owned())]),
                verified: true,
            },
            None,
        )
        .expect_err("missing account and zone must be rejected");
    assert!(matches!(error, hl_wizard::WizardError::Validation(_)));

    let outcome = session.apply_event(credentials_event(), None)?;
    assert_eq!(
        outcome,
        StepOutcome::Advanced(Some(WizardStep::TunnelSetup))
    );
    Ok(())
}

#[test]
fn tunnel_credentials_must_be_complete_json() -> Result<()> {
    let mut session = reached_cloudflare_step()?;
    session.apply_event(credentials_event(), None)?;
    assert_eq!(session.current_step(), Some(WizardStep::TunnelSetup));

    let error = session
        .apply_event(
            WizardEvent::TunnelConfigured {
                tunnel_id: "tunnel-123".to_owned(),
                credentials_json: Zeroizing::new("not json".to_owned()),
            },
            None,
        )
        .expect_err("non-JSON credentials must be rejected");
    assert!(matches!(error, hl_wizard::WizardError::Validation(_)));

    let error = session
        .apply_event(
            WizardEvent::TunnelConfigured {
                tunnel_id: "tunnel-123".to_owned(),
                credentials_json: Zeroizing::new(r#"{"AccountTag":"account"}"#.to_owned()),
            },
            None,
        )
        .expect_err("missing tunnel fields must be rejected");
    assert!(matches!(error, hl_wizard::WizardError::Validation(_)));

    let outcome = session.apply_event(
        WizardEvent::TunnelConfigured {
            tunnel_id: "tunnel-123".to_owned(),
            credentials_json: Zeroizing::new(
                r#"{"AccountTag":"account","TunnelSecret":"secret","TunnelID":"tunnel-123"}"#
                    .to_owned(),
            ),
        },
        None,
    )?;
    assert_eq!(
        outcome,
        StepOutcome::Advanced(Some(WizardStep::TotpEnrollment))
    );
    assert_eq!(
        session
            .node_data()
            .and_then(|data| data.tunnel_id.as_deref()),
        Some("tunnel-123")
    );
    Ok(())
}
