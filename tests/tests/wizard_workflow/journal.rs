//! Resume compatibility for journals written before the access-email step.

use anyhow::Result;
use hl_wizard::{StepOutcome, WizardEvent, WizardStep, resume_transaction};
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
