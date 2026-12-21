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
        WizardEvent::HostPrerequisitesVerified { verified: true },
        None,
    )?;
    assert_eq!(
        outcome,
        StepOutcome::Advanced(Some(WizardStep::MasterKeyBackup))
    );
    session.apply_event(WizardEvent::MasterKeyConfirmed { confirmed: true }, None)?;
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
        WizardEvent::CloudflareCredentials {
            secrets: BTreeMap::from([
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
    let outcome = session.apply_event(
        WizardEvent::AdminCredentials {
            secrets: BTreeMap::from([("RESTIC_PASSWORD".to_owned(), "pass".to_owned())]),
            restic_repository: Some("s3:https://example.com/bucket".to_owned()),
        },
        None,
    )?;
    assert_eq!(
        outcome,
        StepOutcome::Advanced(Some(WizardStep::AccessEmails))
    );
    let outcome = session.apply_event(
        WizardEvent::AccessEmails {
            emails: vec!["ops@example.com".to_owned()],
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
    assert_eq!(
        manifest.ingress.access_emails,
        vec!["ops@example.com".to_owned()]
    );

    let vault = load_vault(env.layout(), &identity)?;
    assert_eq!(
        vault.admin_value("RESTIC_REPOSITORY"),
        Some("s3:https://example.com/bucket")
    );
    assert_eq!(vault.admin_value("CF_TUNNEL_ID"), Some("tunnel-123"));
    let web_token = vault
        .admin_value("WEB_API_TOKEN")
        .expect("init must persist WEB_API_TOKEN");
    assert_eq!(web_token.len(), 64, "token must be 32 random bytes as hex");
    assert!(
        web_token
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    );
    let credentials = std::fs::read_to_string(env.layout().cloudflared_credentials_path())?;
    assert!(credentials.contains("\"TunnelID\":\"tunnel-123\""));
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
        WizardEvent::HostPrerequisitesVerified { verified: true },
        None,
    )?;
    session.apply_event(WizardEvent::MasterKeyConfirmed { confirmed: true }, None)?;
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
    session.apply_event(
        WizardEvent::CloudflareCredentials {
            secrets: BTreeMap::from([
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
    save_session(env.layout(), &session)?;
    drop(session);

    let pending = list_pending_transactions(env.layout())?;
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].session.next_step, 7);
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
