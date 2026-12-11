use std::collections::BTreeMap;

use anyhow::Result;
use hl_core::Manifest;
use hl_secrets::{VaultIdentity, load_totp, load_vault};
use hl_wizard::{
    StepOutcome, WizardEvent, WizardSession, WizardStep, commit_session, journal_path,
    list_pending_transactions, resume_transaction, save_session,
};
use homelab_tests::TestEnv;

#[test]
fn init_flow_journals_each_step_and_commits_atomically() -> Result<()> {
    let env = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    let mut session = WizardSession::start_init("init-01", 1_700_000_000);

    save_session(env.layout(), &session)?;
    let journal = journal_path(env.layout(), &session);
    assert!(journal.is_file());

    let outcome = session.apply_event(
        WizardEvent::NodeIdentity {
            name: "node-01".to_owned(),
        },
        None,
    )?;
    assert_eq!(outcome, StepOutcome::Advanced(Some(WizardStep::RootDomain)));
    save_session(env.layout(), &session)?;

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
        WizardEvent::TotpEnrollment {
            seed: vec![7_u8; 20],
        },
        None,
    )?;
    let outcome = session.apply_event(
        WizardEvent::AdminCredentials {
            secrets: BTreeMap::from([("RESTIC_PASSWORD".to_owned(), "pass".to_owned())]),
            restic_repository: Some("s3:https://example.com/bucket".to_owned()),
        },
        None,
    )?;
    assert_eq!(outcome, StepOutcome::Advanced(None));
    assert!(session.is_complete());

    commit_session(env.layout(), &identity, &session)?;
    assert!(!journal.exists(), "journal must be removed after commit");

    let manifest =
        Manifest::from_toml_str(&std::fs::read_to_string(env.layout().manifest_path())?)?;
    assert_eq!(manifest.node.name, "node-01");
    assert_eq!(manifest.node.domain, "example.com");
    assert_eq!(manifest.node.tailscale_ip, "100.64.0.10");
    assert_eq!(manifest.node.proxy_network, "proxy-net");
    assert!(manifest.backup.is_some());
    assert_eq!(manifest.ingress.cf_api_token_key, "CF_API_TOKEN");

    let vault = load_vault(env.layout(), &identity)?;
    assert_eq!(
        vault.admin_value("RESTIC_REPOSITORY"),
        Some("s3:https://example.com/bucket")
    );
    let totp = load_totp(env.layout(), &identity)?;
    assert_eq!(totp.secret_bytes(), &[7_u8; 20]);
    Ok(())
}

#[test]
fn crashed_wizard_resumes_at_saved_step_and_discard_cleans_up() -> Result<()> {
    let env = TestEnv::new()?;
    let mut session = WizardSession::start_init("crash-01", 1_700_000_000);
    save_session(env.layout(), &session)?;

    session.apply_event(
        WizardEvent::NodeIdentity {
            name: "node-02".to_owned(),
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::RootDomain {
            domain: "homelab.dev".to_owned(),
        },
        None,
    )?;
    session.apply_event(
        WizardEvent::TailscaleIp {
            ip: "100.64.0.20".to_owned(),
        },
        None,
    )?;
    save_session(env.layout(), &session)?;
    drop(session);

    let pending = list_pending_transactions(env.layout())?;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].session.next_step, 3);
    assert_eq!(
        pending[0].session.current_step(),
        Some(WizardStep::TotpEnrollment)
    );

    let resumed = resume_transaction(&pending[0].path)?;
    assert_eq!(
        resumed
            .node_data()
            .and_then(|data| data.node_name.as_deref()),
        Some("node-02")
    );
    assert_eq!(
        resumed
            .node_data()
            .and_then(|data| data.root_domain.as_deref()),
        Some("homelab.dev")
    );

    assert!(hl_wizard::discard_transaction(&pending[0].path).is_ok());
    assert!(list_pending_transactions(env.layout())?.is_empty());
    assert!(hl_wizard::discard_transaction(&pending[0].path).is_ok());
    Ok(())
}

#[test]
fn tailscale_ip_validation_enforces_cgnat_range() -> Result<()> {
    for ip in ["100.64.0.1", "100.127.255.254"] {
        let mut session = WizardSession::start_init("ts-ok", 1_700_000_000);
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
        session.apply_event(
            WizardEvent::TailscaleIp { ip: ip.to_owned() },
            None,
        )?;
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
