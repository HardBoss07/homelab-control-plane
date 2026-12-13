use anyhow::Result;
use hl_secrets::TotpSeed;
use hl_wizard::{StepOutcome, WizardEvent, WizardSession, WizardStep};

const NOW: u64 = 1_700_000_000;

fn reached_totp_step() -> Result<WizardSession> {
    let mut session = WizardSession::start_init("totp-01", NOW);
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
    session.apply_event(
        WizardEvent::CloudflareCredentials {
            secrets: std::collections::BTreeMap::from([
                ("CF_API_TOKEN".to_owned(), "token".to_owned()),
                ("CF_ACCOUNT_ID".to_owned(), "account".to_owned()),
                ("CF_ZONE_ID".to_owned(), "zone".to_owned()),
            ]),
            verified: true,
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::TunnelConfigured {
            tunnel_id: "tunnel-123".to_owned(),
            credentials_json: zeroize::Zeroizing::new(
                r#"{"AccountTag":"account","TunnelSecret":"secret","TunnelID":"tunnel-123"}"#
                    .to_owned(),
            ),
        },
        None,
    )?;
    Ok(session)
}

#[test]
fn live_totp_code_is_required_before_advancing() -> Result<()> {
    let mut session = reached_totp_step()?;
    assert_eq!(session.current_step(), Some(WizardStep::TotpEnrollment));
    let seed = vec![7_u8; 20];
    let valid = TotpSeed::from_slice(&seed)?.generate_code(
        hl_wizard::TOTP_ISSUER,
        hl_wizard::TOTP_ACCOUNT,
        NOW,
    )?;
    let invalid = format!("0{}", &valid[1..]);

    let error = session
        .apply_event(
            WizardEvent::TotpEnrollment {
                seed: seed.clone(),
                verification_code: invalid,
                unix_time: NOW,
            },
            None,
        )
        .expect_err("an invalid TOTP code must be rejected");
    assert!(matches!(error, hl_wizard::WizardError::Validation(_)));
    assert_eq!(session.current_step(), Some(WizardStep::TotpEnrollment));

    let outcome = session.apply_event(
        WizardEvent::TotpEnrollment {
            seed,
            verification_code: valid,
            unix_time: NOW,
        },
        None,
    )?;
    assert_eq!(
        outcome,
        StepOutcome::Advanced(Some(WizardStep::AdminCredentials))
    );
    Ok(())
}
