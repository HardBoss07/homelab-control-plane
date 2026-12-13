use std::collections::BTreeMap;

use anyhow::Result;
use hl_wizard::{StepOutcome, WizardEvent, WizardSession, WizardStep};

#[test]
fn host_prerequisites_must_be_verified_before_advancing() -> Result<()> {
    let mut session = WizardSession::start_init("host-01", 1_700_000_000);
    assert_eq!(session.current_step(), Some(WizardStep::HostPrerequisites));
    let error = session
        .apply_event(
            WizardEvent::HostPrerequisitesVerified { verified: false },
            None,
        )
        .expect_err("unverified prerequisites must be rejected");
    assert!(matches!(error, hl_wizard::WizardError::Validation(_)));
    assert_eq!(session.current_step(), Some(WizardStep::HostPrerequisites));

    let outcome = session.apply_event(
        WizardEvent::HostPrerequisitesVerified { verified: true },
        None,
    )?;
    assert_eq!(
        outcome,
        StepOutcome::Advanced(Some(WizardStep::MasterKeyBackup))
    );
    assert!(
        session
            .node_data()
            .is_some_and(|data| data.prerequisites_verified)
    );

    let outcome = session.apply_event(WizardEvent::MasterKeyConfirmed { confirmed: true }, None)?;
    assert_eq!(
        outcome,
        StepOutcome::Advanced(Some(WizardStep::NodeIdentity))
    );
    assert!(
        session
            .node_data()
            .is_some_and(|data| data.master_key_confirmed)
    );
    Ok(())
}

#[test]
fn master_key_backup_must_be_confirmed_before_advancing() -> Result<()> {
    let mut session = WizardSession::start_init("master-key-01", 1_700_000_000);
    session.apply_event(
        WizardEvent::HostPrerequisitesVerified { verified: true },
        None,
    )?;
    assert_eq!(session.current_step(), Some(WizardStep::MasterKeyBackup));
    let error = session
        .apply_event(WizardEvent::MasterKeyConfirmed { confirmed: false }, None)
        .expect_err("unconfirmed master key backup must be rejected");
    assert!(matches!(error, hl_wizard::WizardError::Validation(_)));
    assert_eq!(session.current_step(), Some(WizardStep::MasterKeyBackup));

    let outcome = session.apply_event(WizardEvent::MasterKeyConfirmed { confirmed: true }, None)?;
    assert_eq!(
        outcome,
        StepOutcome::Advanced(Some(WizardStep::NodeIdentity))
    );
    Ok(())
}

#[test]
fn invalid_transitions_and_auto_generated_secrets_are_rejected_or_safe() -> Result<()> {
    let mut session = WizardSession::start_init("bad-01", 1_700_000_000);
    assert!(
        session
            .apply_event(
                WizardEvent::RootDomain {
                    domain: "x.dev".into()
                },
                None
            )
            .is_err()
    );
    assert!(
        session
            .apply_event(
                WizardEvent::NodeIdentity {
                    name: "bad name".into()
                },
                None
            )
            .is_err()
    );
    assert!(session.apply_event(WizardEvent::Back, None).is_err());

    let secret = hl_wizard::generate_secret(16);
    assert_eq!(secret.len(), 32);
    assert!(
        secret
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    );
    assert_ne!(secret, hl_wizard::generate_secret(16));

    let missing = hl_wizard::missing_cloudflare_keys(&BTreeMap::new());
    assert_eq!(missing.len(), 4);
    Ok(())
}

#[test]
fn tailscale_ip_validation_enforces_cgnat_range() -> Result<()> {
    for ip in ["100.64.0.1", "100.127.255.254"] {
        let mut session = WizardSession::start_init("ts-ok", 1_700_000_000);
        session.apply_event(
            WizardEvent::HostPrerequisitesVerified { verified: true },
            None,
        )?;
        session.apply_event(WizardEvent::MasterKeyConfirmed { confirmed: true }, None)?;
        session.apply_event(
            WizardEvent::NodeIdentity {
                name: "node-ts".to_owned(),
            },
            None,
        )?;
        session.apply_event(
            WizardEvent::RootDomain {
                domain: "example.com".to_owned(),
            },
            None,
        )?;
        session.apply_event(WizardEvent::TailscaleIp { ip: ip.to_owned() }, None)?;
        assert_eq!(
            session
                .node_data()
                .and_then(|data| data.tailscale_ip.as_deref()),
            Some(ip)
        );
    }

    for ip in ["100.63.255.255", "100.128.0.0"] {
        let mut session = WizardSession::start_init("ts-bad", 1_700_000_000);
        session.apply_event(
            WizardEvent::HostPrerequisitesVerified { verified: true },
            None,
        )?;
        session.apply_event(WizardEvent::MasterKeyConfirmed { confirmed: true }, None)?;
        session.apply_event(
            WizardEvent::NodeIdentity {
                name: "node-ts".to_owned(),
            },
            None,
        )?;
        session.apply_event(
            WizardEvent::RootDomain {
                domain: "example.com".to_owned(),
            },
            None,
        )?;
        assert!(
            session
                .apply_event(WizardEvent::TailscaleIp { ip: ip.to_owned() }, None)
                .is_err(),
            "{ip} must be rejected"
        );
    }
    Ok(())
}
