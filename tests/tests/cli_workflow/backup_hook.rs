//! Database dump pre-hook validation and preset hook selection.

use anyhow::Result;
use hl_core::SourceType;
use hl_wizard::{AddStackData, WizardEvent, WizardStep};
use homelab_tests::TestEnv;

use super::common::{Reply, ScriptedPrompt};

#[test]
fn backup_hook_validation_rejects_booleans_and_trims() {
    for invalid in ["yes", "NO", "y", "n", "true", "False", "YES"] {
        assert!(
            hl_cli::wizard::add::validate_backup_hook(invalid).is_err(),
            "{invalid} must be rejected"
        );
    }
    assert_eq!(
        hl_cli::wizard::add::validate_backup_hook("").expect("blank skips"),
        None
    );
    assert_eq!(
        hl_cli::wizard::add::validate_backup_hook("   ").expect("whitespace skips"),
        None
    );
    assert_eq!(
        hl_cli::wizard::add::validate_backup_hook(" pg_dump -U app app ").expect("valid command"),
        Some("pg_dump -U app app".to_owned())
    );
}

#[test]
fn add_preset_backup_hook_offers_selector_and_validates_custom() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let data = AddStackData {
        source_type: Some(SourceType::Preset),
        location: Some("immich".to_owned()),
        ..AddStackData::default()
    };

    let mut preset_prompt = ScriptedPrompt::new(vec![Reply::Select(0)]);
    let event =
        hl_cli::wizard::add::next_event(WizardStep::BackupHook, &data, layout, &mut preset_prompt)?;
    match event {
        WizardEvent::BackupHookSelected { hook } => {
            assert_eq!(hook.as_deref(), Some("pg_dump -U immich immich"));
        }
        other => anyhow::bail!("unexpected event: {other:?}"),
    }

    let mut skip_prompt = ScriptedPrompt::new(vec![Reply::Select(1)]);
    let event =
        hl_cli::wizard::add::next_event(WizardStep::BackupHook, &data, layout, &mut skip_prompt)?;
    match event {
        WizardEvent::BackupHookSelected { hook } => assert!(hook.is_none()),
        other => anyhow::bail!("unexpected event: {other:?}"),
    }

    let mut custom_prompt = ScriptedPrompt::new(vec![
        Reply::Select(2),
        Reply::Text("yes".into()),
        Reply::Text("pg_dump -U custom custom".into()),
    ]);
    let event =
        hl_cli::wizard::add::next_event(WizardStep::BackupHook, &data, layout, &mut custom_prompt)?;
    match event {
        WizardEvent::BackupHookSelected { hook } => {
            assert_eq!(hook.as_deref(), Some("pg_dump -U custom custom"));
        }
        other => anyhow::bail!("unexpected event: {other:?}"),
    }
    assert!(
        custom_prompt
            .messages()
            .contains("not a database dump command")
    );
    Ok(())
}

#[test]
fn add_without_preset_hook_rejects_boolean_and_skips_blank() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let data = AddStackData::default();
    let mut prompt =
        ScriptedPrompt::new(vec![Reply::Text("yes".into()), Reply::Text(String::new())]);
    let event =
        hl_cli::wizard::add::next_event(WizardStep::BackupHook, &data, layout, &mut prompt)?;
    match event {
        WizardEvent::BackupHookSelected { hook } => assert!(hook.is_none()),
        other => anyhow::bail!("unexpected event: {other:?}"),
    }
    assert!(prompt.messages().contains("not a database dump command"));
    Ok(())
}
