//! Gated master key backup output for `hl-cli init`.
//!
//! The `MasterKeyBackup` step must show the secret key behind its own
//! confirm gate and only then reveal the public recipient. A declined
//! gate aborts the step so the journal stays recoverable.

use anyhow::{Context, Result};
use hl_secrets::VaultIdentity;
use hl_wizard::{NodeInitData, WizardEvent, WizardStep};
use homelab_tests::TestEnv;

use super::common::{Reply, ScriptedPrompt};

fn setup(env: &TestEnv) -> Result<(VaultIdentity, hl_core::PathLayout)> {
    let layout = env.layout().clone();
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(&layout, &identity)?;
    Ok((identity, layout))
}

async fn run_step(
    layout: &hl_core::PathLayout,
    prompt: &mut ScriptedPrompt,
) -> Result<WizardEvent> {
    hl_cli::wizard::init::next_event(
        WizardStep::MasterKeyBackup,
        prompt,
        layout,
        &NodeInitData::default(),
        false,
    )
    .await
}

fn qr_row_count(messages: &str) -> usize {
    messages
        .lines()
        .filter(|line| line.contains('▀') || line.contains('▄') || line.contains('█'))
        .count()
}

#[tokio::test]
async fn master_key_backup_gates_secret_before_recipient() -> Result<()> {
    let env = TestEnv::new()?;
    let (identity, layout) = setup(&env)?;
    let mut prompt = ScriptedPrompt::new(vec![Reply::Confirm(true), Reply::Confirm(true)]);

    let event = run_step(&layout, &mut prompt).await?;
    assert!(matches!(
        event,
        WizardEvent::MasterKeyConfirmed { confirmed: true }
    ));

    let messages = prompt.messages();
    assert!(messages.contains("Master age secret key:"));
    assert!(messages.contains(identity.secret_key().as_str()));
    assert!(messages.contains("Master age public recipient:"));
    assert!(messages.contains(&identity.recipient_string()));
    let secret_at = messages
        .find("Master age secret key:")
        .context("secret key line missing")?;
    let recipient_at = messages
        .find("Master age public recipient:")
        .context("recipient line missing")?;
    assert!(
        secret_at < recipient_at,
        "the secret key must be shown and gated before the recipient"
    );
    assert_eq!(prompt.confirm_labels().len(), 2);
    assert!(
        qr_row_count(&messages[..recipient_at]) > 10,
        "Gate 1 must render the secret key QR before the recipient section"
    );
    assert!(
        qr_row_count(&messages[recipient_at..]) > 10,
        "Gate 2 must render the public recipient QR"
    );
    Ok(())
}

#[tokio::test]
async fn totp_enrollment_prints_uri_and_qr_before_verification() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let data = NodeInitData {
        node_name: Some("synthetic-node".into()),
        ..NodeInitData::default()
    };
    // The arm loops until a valid 6-digit code is entered. Stop after the
    // confirmation with an exhausted script so the rendered output is
    // inspected without inventing a real authenticator code.
    let mut prompt = ScriptedPrompt::new(vec![Reply::Confirm(true)]);

    let result = hl_cli::wizard::init::next_event(
        WizardStep::TotpEnrollment,
        &mut prompt,
        layout,
        &data,
        false,
    )
    .await;
    assert!(
        result.is_err(),
        "the step must keep prompting until a valid verification code is entered"
    );

    let messages = prompt.messages();
    assert!(
        messages.contains("otpauth://totp/"),
        "the plain-text otpauth URI must be displayed"
    );
    assert!(
        messages.contains("synthetic-node"),
        "the URI must use the synthetic node name as issuer"
    );
    assert!(
        qr_row_count(&messages) > 10,
        "the terminal QR code must be displayed"
    );
    let uri_at = messages.find("otpauth://totp/").context("URI missing")?;
    assert!(
        messages[..uri_at]
            .lines()
            .any(|line| line.contains('▄') || line.contains('▀') || line.contains('█')),
        "the QR code must render before the plain-text URI"
    );
    assert_eq!(prompt.confirm_labels().len(), 1);
    assert!(
        prompt.confirm_labels()[0].contains("scanned and saved the TOTP seed"),
        "the confirmation prompt must remain in place"
    );
    Ok(())
}

#[tokio::test]
async fn declining_the_secret_gate_aborts_before_showing_the_recipient() -> Result<()> {
    let env = TestEnv::new()?;
    let (identity, layout) = setup(&env)?;
    let mut prompt = ScriptedPrompt::new(vec![Reply::Confirm(false)]);

    let result = run_step(&layout, &mut prompt).await;
    assert!(
        result.is_err(),
        "a declined secret backup gate must abort the step"
    );

    let messages = prompt.messages();
    assert!(messages.contains("Master age secret key:"));
    assert!(
        !messages.contains(&identity.recipient_string()),
        "the recipient must not be shown when the secret gate is declined"
    );
    assert_eq!(prompt.confirm_labels().len(), 1);
    Ok(())
}

#[tokio::test]
async fn declining_the_recipient_gate_aborts_without_confirming() -> Result<()> {
    let env = TestEnv::new()?;
    let (identity, layout) = setup(&env)?;
    let mut prompt = ScriptedPrompt::new(vec![Reply::Confirm(true), Reply::Confirm(false)]);

    let result = run_step(&layout, &mut prompt).await;
    assert!(
        result.is_err(),
        "a declined recipient gate must abort the step"
    );

    let messages = prompt.messages();
    assert!(
        messages.contains(&identity.recipient_string()),
        "the recipient gate must be shown before it can be declined"
    );
    assert_eq!(prompt.confirm_labels().len(), 2);
    Ok(())
}
