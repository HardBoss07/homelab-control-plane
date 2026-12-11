use anyhow::Result;
use hl_cli::cli::SecretCommand;
use hl_cli::commands::{secret, session};

use super::common::{Reply, ScriptedPrompt, initialized};

#[test]
fn secret_set_rotate_and_list_never_print_values() -> Result<()> {
    let (env, identity) = initialized()?;
    let layout = env.layout();

    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(0),
        Reply::Text("API_TOKEN".into()),
        Reply::Password("first-value".into()),
    ]);
    secret::run(layout, &mut prompt, &SecretCommand::Set)?;
    let vault = hl_secrets::load_vault(layout, &identity)?;
    let before = vault.admin_value("API_TOKEN").expect("api token");
    assert_eq!(before, "first-value");

    let mut prompt = ScriptedPrompt::new(vec![Reply::Select(0), Reply::Select(0)]);
    secret::run(layout, &mut prompt, &SecretCommand::Rotate)?;
    let vault = hl_secrets::load_vault(layout, &identity)?;
    let after = vault.admin_value("API_TOKEN").expect("api token");
    assert_ne!(after, before);

    let mut prompt = ScriptedPrompt::new(vec![]);
    secret::run(layout, &mut prompt, &SecretCommand::List)?;
    let output = prompt.messages();
    assert!(output.contains("API_TOKEN"));
    assert!(!output.contains(after));
    assert!(!output.contains(before));
    Ok(())
}

#[test]
fn discard_removes_pending_wizard_session() -> Result<()> {
    let (env, _) = initialized()?;
    let layout = env.layout();
    let engine = hl_wizard::WizardEngine::start_add_stack(
        layout.clone(),
        "discard-test".to_owned(),
        1_700_000_000,
    )?;
    let _ = engine.session();
    assert_eq!(session::add_stack_sessions(layout)?.len(), 1);

    let mut prompt = ScriptedPrompt::new(vec![Reply::Select(0)]);
    session::discard(layout, &mut prompt)?;
    assert!(session::add_stack_sessions(layout)?.is_empty());
    Ok(())
}
