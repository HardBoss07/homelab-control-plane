//! Init follow-up fixes: Restic prefill, resume timestamps, QUIC tuning, and
//! actionable permission messages.

use std::collections::BTreeMap;

use anyhow::Result;
use hl_cli::commands::init::prompt_restic_repository;
use hl_cli::commands::session::describe_at;
use hl_cli::rmem::{
    QUIC_BUFFER_TARGET_BYTES, RMEM_DROPIN_PATH, RMEM_SYSCTL_KEY, WMEM_SYSCTL_KEY, below_threshold,
    dropin_content, manual_commands, parse_buffer_value,
};
use hl_secrets::VaultIdentity;
use hl_wizard::{WizardEngine, WizardEvent, WizardSession};
use homelab_tests::TestEnv;

use super::common::{Reply, ScriptedPrompt};

#[test]
fn restic_prompt_prefills_editable_default_and_blank_disables() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let expected = layout.root().join("backups").join("restic");
    let mut prompt = ScriptedPrompt::new(vec![Reply::Text(String::new())]);
    let repository = prompt_restic_repository(layout, &mut prompt, false)?;
    assert!(repository.is_empty(), "clearing the field disables backups");
    assert_eq!(
        prompt.default_for("Restic repository path or URI"),
        Some(expected.to_string_lossy().into_owned())
    );
    assert!(prompt.messages().contains("clear"));
    Ok(())
}

#[test]
fn resume_timestamp_is_local_minutes_and_has_no_duplicate_flow_label() {
    let session = WizardSession::start_init("resume-time", 1_700_000_000);
    let ten_minutes = describe_at(&session, 1_700_000_600);
    assert!(ten_minutes.contains("(10 mins ago)"), "{ten_minutes}");
    assert!(
        ten_minutes.contains("created ")
            && !ten_minutes.contains("init-node")
            && !ten_minutes.contains("node initialization init-node"),
        "{ten_minutes}"
    );
    let created = ten_minutes
        .split("created ")
        .nth(1)
        .and_then(|rest| rest.split(" (").next())
        .unwrap_or_default();
    assert_eq!(
        created.len(),
        16,
        "timestamp must be YYYY-MM-DD HH:MM: {created}"
    );
    assert!(!created.ends_with(':'), "no seconds allowed: {created}");

    let day_and_half = describe_at(&session, 1_700_000_000 + 86_400 + 1_800);
    assert!(
        day_and_half.contains("(1 day 30 mins ago)"),
        "{day_and_half}"
    );
}

#[test]
fn quic_buffer_helpers_cover_both_knobs() {
    assert_eq!(QUIC_BUFFER_TARGET_BYTES, 7_340_032);
    assert!(below_threshold(QUIC_BUFFER_TARGET_BYTES - 1));
    assert!(!below_threshold(QUIC_BUFFER_TARGET_BYTES));
    assert_eq!(parse_buffer_value("7340032\n"), Some(7_340_032));
    assert_eq!(parse_buffer_value("bad"), None);

    let dropin = dropin_content();
    assert_eq!(
        dropin,
        "net.core.rmem_max = 7340032\nnet.core.wmem_max = 7340032\n"
    );
    let commands = manual_commands();
    assert!(commands.iter().any(|command| command
        == &format!("sudo sysctl -w {RMEM_SYSCTL_KEY}={QUIC_BUFFER_TARGET_BYTES}")));
    assert!(commands.iter().any(|command| command
        == &format!("sudo sysctl -w {WMEM_SYSCTL_KEY}={QUIC_BUFFER_TARGET_BYTES}")));
    assert!(
        commands
            .iter()
            .any(|command| command.contains(RMEM_DROPIN_PATH)
                && command.contains(RMEM_SYSCTL_KEY)
                && command.contains(WMEM_SYSCTL_KEY)),
        "the drop-in command must persist both keys: {commands:?}"
    );
}

#[test]
fn fresh_init_choice_discards_pending_encrypted_state() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(layout, &identity)?;
    let mut engine = WizardEngine::start_init(layout.clone(), "temp-03", 1_700_000_000)?;
    for event in [
        WizardEvent::HostPrerequisitesVerified { verified: true },
        WizardEvent::MasterKeyConfirmed { confirmed: true },
        WizardEvent::NodeIdentity {
            name: "node-temp".to_owned(),
        },
        WizardEvent::RootDomain {
            domain: "example.com".to_owned(),
        },
        WizardEvent::TailscaleIp {
            ip: "100.64.0.10".to_owned(),
        },
        WizardEvent::CloudflareCredentials {
            secrets: BTreeMap::from([
                ("CF_API_TOKEN".to_owned(), "token-secret".to_owned()),
                ("CF_ACCOUNT_ID".to_owned(), "account-secret".to_owned()),
                ("CF_ZONE_ID".to_owned(), "zone-secret".to_owned()),
            ]),
            verified: true,
        },
    ] {
        engine.apply(event, None)?;
    }
    drop(engine);

    let mut prompt = ScriptedPrompt::new(vec![Reply::Select(1)]);
    let transaction = hl_cli::commands::session::offer_init_resume(layout, &mut prompt)?;
    assert!(transaction.is_none());
    assert!(hl_wizard::list_pending_transactions(layout)?.is_empty());
    assert!(
        prompt
            .messages()
            .contains("Discarded interrupted node initialization")
    );
    Ok(())
}
