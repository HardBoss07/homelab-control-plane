//! Resume compatibility for journals written before the access-email step.

use std::collections::BTreeSet;

use anyhow::Result;
use hl_wizard::{
    StepOutcome, WIZARD_TRANSACTION_TTL_SECS, WizardEvent, WizardSession, WizardStep,
    list_pending_transactions, prune_expired_transactions_except, resume_transaction, save_session,
    wrap_secrets,
};
use homelab_tests::TestEnv;

use super::common::pending_init_session;

/// A journal serialized by the pre-access-email build: it completed the nine
/// original steps and carries no `access_emails` field at all.
const LEGACY_JOURNAL: &str = r#"{
  "id": "legacy-01",
  "created_at": 1700000000,
  "next_step": 9,
  "data": {
    "kind": "init-node",
    "node_name": "node-01",
    "root_domain": "example.com",
    "tailscale_ip": "100.64.0.10",
    "tunnel_id": "tunnel-123",
    "prerequisites_verified": true,
    "master_key_confirmed": true,
    "restic_repository": "s3:https://example.com/bucket"
  }
}"#;

#[test]
fn legacy_init_journal_resumes_at_access_emails_step() -> Result<()> {
    let env = TestEnv::new()?;
    let dir = env.layout().transactions_dir();
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("init-node-legacy-01.wizard.tmp");
    std::fs::write(&path, LEGACY_JOURNAL.as_bytes())?;

    let mut session = resume_transaction(&path)?;
    assert!(
        session
            .node_data()
            .is_none_or(|data| data.access_emails.is_empty()),
        "legacy journals must deserialize with an empty email list"
    );
    assert_eq!(session.current_step(), Some(WizardStep::AccessEmails));

    let outcome = session.apply_event(
        WizardEvent::AccessEmails {
            emails: vec!["ops@example.com".to_owned()],
        },
        None,
    )?;
    assert_eq!(outcome, StepOutcome::Advanced(None));
    assert_eq!(
        session.node_data().map(|data| data.access_emails.clone()),
        Some(vec!["ops@example.com".to_owned()])
    );
    Ok(())
}

#[test]
fn init_flow_accepts_an_empty_email_list_as_an_explicit_skip() -> Result<()> {
    let mut session = pending_init_session()?;
    assert_eq!(session.current_step(), Some(WizardStep::AccessEmails));

    let outcome = session.apply_event(WizardEvent::AccessEmails { emails: Vec::new() }, None)?;
    assert_eq!(outcome, StepOutcome::Advanced(None));
    assert!(session.is_complete());
    assert!(
        session
            .node_data()
            .is_some_and(|data| data.access_emails.is_empty()),
        "an explicit skip must commit an empty email list"
    );
    Ok(())
}

#[test]
fn init_flow_rejects_malformed_access_emails() -> Result<()> {
    let mut session = pending_init_session()?;
    assert_eq!(session.current_step(), Some(WizardStep::AccessEmails));

    let error = session
        .apply_event(
            WizardEvent::AccessEmails {
                emails: vec!["not-an-email".to_owned()],
            },
            None,
        )
        .expect_err("malformed emails must be rejected");
    assert!(
        error.to_string().contains("email"),
        "error should mention the email problem: {error}"
    );
    assert_eq!(
        session.current_step(),
        Some(WizardStep::AccessEmails),
        "a rejected email must keep the wizard at the same step"
    );
    Ok(())
}

#[test]
fn expired_journals_are_pruned_but_active_and_fresh_sessions_survive() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let expired = WizardSession::start_init("expired-01", 1_000);
    let active = WizardSession::start_init("active-01", 1_000);
    let fresh_at = 1_000 + WIZARD_TRANSACTION_TTL_SECS;
    let fresh = WizardSession::start_init("fresh-01", fresh_at);
    let expired_path = save_session(layout, &expired)?;
    let active_path = save_session(layout, &active)?;
    let fresh_path = save_session(layout, &fresh)?;

    let now = fresh_at + 1;
    let active_ids = BTreeSet::from(["active-01".to_owned()]);
    let removed = prune_expired_transactions_except(layout, now, &active_ids)?;

    assert_eq!(removed, vec![expired_path.clone()]);
    assert!(!expired_path.exists(), "expired journal must be deleted");
    assert!(
        active_path.exists(),
        "live session journal must be preserved"
    );
    assert!(fresh_path.exists(), "fresh journal must be preserved");

    let pending = list_pending_transactions(layout)?;
    let ids: Vec<&str> = pending
        .iter()
        .map(|entry| entry.session.id.as_str())
        .collect();
    assert_eq!(ids, vec!["active-01", "fresh-01"]);
    Ok(())
}

#[test]
fn interrupted_discovery_never_exposes_session_secret_values() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut session = WizardSession::start_add_stack("secret-flow", 1_700_000_000);
    session
        .add_stack_data()
        .map(|_| ())
        .ok_or_else(|| anyhow::anyhow!("expected add-stack session"))?;
    if let hl_wizard::FlowData::AddStack(data) = &mut session.data {
        data.secrets = wrap_secrets(std::collections::BTreeMap::from([(
            "MYSQL_ROOT_PASSWORD".to_owned(),
            "top-secret-root-value".to_owned(),
        )]));
    }
    let path = save_session(layout, &session)?;
    let raw = std::fs::read_to_string(&path)?;
    assert!(
        !raw.contains("top-secret-root-value"),
        "journal must never serialize secret values:\n{raw}"
    );

    let pending = list_pending_transactions(layout)?;
    assert_eq!(pending.len(), 1);
    let discovered = &pending[0].session;
    assert_eq!(discovered.id, "secret-flow");
    assert!(
        discovered
            .add_stack_data()
            .is_some_and(|data| data.secrets.is_empty()),
        "discovered session must not carry secret values"
    );
    Ok(())
}
