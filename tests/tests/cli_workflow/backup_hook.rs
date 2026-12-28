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
fn add_preset_backup_hook_uses_editable_db_default() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let immich = AddStackData {
        source_type: Some(SourceType::Preset),
        location: Some("immich".to_owned()),
        ..AddStackData::default()
    };

    let mut accept = ScriptedPrompt::new(vec![Reply::Text(
        "PGPASSWORD=\"$POSTGRES_PASSWORD\" pg_dump -U immich immich".into(),
    )]);
    let event =
        hl_cli::wizard::add::next_event(WizardStep::BackupHook, &immich, layout, &mut accept)?;
    match event {
        WizardEvent::BackupHookSelected { hook } => {
            assert_eq!(
                hook.as_deref(),
                Some("PGPASSWORD=\"$POSTGRES_PASSWORD\" pg_dump -U immich immich")
            );
        }
        other => anyhow::bail!("unexpected event: {other:?}"),
    }
    assert_eq!(
        accept.default_for("Database dump pre-hook"),
        Some("PGPASSWORD=\"$POSTGRES_PASSWORD\" pg_dump -U immich immich".to_owned())
    );
    assert!(accept.messages().contains("Enter accepts the default"));

    let mut override_prompt =
        ScriptedPrompt::new(vec![Reply::Text("pg_dump -U custom custom".into())]);
    let event = hl_cli::wizard::add::next_event(
        WizardStep::BackupHook,
        &immich,
        layout,
        &mut override_prompt,
    )?;
    match event {
        WizardEvent::BackupHookSelected { hook } => {
            assert_eq!(hook.as_deref(), Some("pg_dump -U custom custom"));
        }
        other => anyhow::bail!("unexpected event: {other:?}"),
    }

    let nextcloud = AddStackData {
        source_type: Some(SourceType::Preset),
        location: Some("nextcloud".to_owned()),
        ..AddStackData::default()
    };
    let mut mariadb =
        ScriptedPrompt::new(vec![Reply::Text("yes".into()), Reply::Text(String::new())]);
    let event =
        hl_cli::wizard::add::next_event(WizardStep::BackupHook, &nextcloud, layout, &mut mariadb)?;
    match event {
        WizardEvent::BackupHookSelected { hook } => assert!(hook.is_none()),
        other => anyhow::bail!("unexpected event: {other:?}"),
    }
    let nextcloud_default = mariadb
        .default_for("Database dump pre-hook")
        .expect("nextcloud default hook");
    assert!(nextcloud_default.contains("mariadb-dump"));
    assert!(nextcloud_default.contains("MYSQL_PWD=\"$MYSQL_PASSWORD\""));
    assert!(!nextcloud_default.contains("-p\"$MYSQL_PASSWORD\""));
    assert!(mariadb.messages().contains("not a database dump command"));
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
    assert!(prompt.default_for("Database dump pre-hook").is_none());
    assert!(prompt.messages().contains("not a database dump command"));
    assert!(!prompt.messages().contains("pg_dump -U app app"));
    Ok(())
}
