use anyhow::Result;
use hl_cli::cli::SecretCommand;
use hl_cli::commands::{secret, session};
use hl_secrets::VaultIdentity;

use super::common::{Reply, ScriptedPrompt, initialized};

fn current_totp(env: &homelab_tests::TestEnv, identity: &VaultIdentity) -> Result<String> {
    let seed = hl_secrets::load_totp(env.layout(), identity)?;
    Ok(seed.generate_code(
        hl_cli::wizard::TOTP_ISSUER,
        hl_cli::wizard::TOTP_ACCOUNT,
        hl_cli::util::now_unix(),
    )?)
}

#[test]
fn admin_secret_set_rejects_missing_totp_code() -> Result<()> {
    let (env, identity) = initialized()?;
    let layout = env.layout();
    let before = hl_secrets::load_vault(layout, &identity)?.admin.clone();

    let mut prompt = ScriptedPrompt::new(vec![Reply::Select(0), Reply::Text(String::new())]);
    let error = secret::run(
        layout,
        &mut prompt,
        &SecretCommand::Set { overwrite: false },
    )
    .expect_err("blank TOTP code must be rejected");
    assert!(
        prompt
            .messages()
            .contains("enter the 6-digit code from your authenticator app"),
        "prompt must report the TOTP validation error: {}",
        prompt.messages()
    );
    assert!(
        error.to_string().contains("ran out of responses"),
        "validation must keep prompting until responses run out: {error}"
    );

    let vault = hl_secrets::load_vault(layout, &identity)?;
    assert_eq!(
        vault.admin.keys().collect::<Vec<_>>(),
        before.keys().collect::<Vec<_>>(),
        "rejected set must not mutate the vault"
    );
    Ok(())
}

#[test]
fn admin_secret_set_rejects_invalid_totp_code() -> Result<()> {
    let (env, identity) = initialized()?;
    let layout = env.layout();

    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(0),
        Reply::Text("000000".into()),
        Reply::Text("API_TOKEN".into()),
        Reply::Password("first-value".into()),
    ]);
    assert!(
        secret::run(
            layout,
            &mut prompt,
            &SecretCommand::Set { overwrite: false }
        )
        .is_err()
    );

    let vault = hl_secrets::load_vault(layout, &identity)?;
    assert!(vault.admin_value("API_TOKEN").is_none());
    Ok(())
}

#[test]
fn admin_secret_set_and_list_require_totp_and_never_print_values() -> Result<()> {
    let (env, identity) = initialized()?;
    let layout = env.layout();
    let code = current_totp(&env, &identity)?;

    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(0),
        Reply::Text(code),
        Reply::Text("API_TOKEN".into()),
        Reply::Password("first-value".into()),
    ]);
    secret::run(
        layout,
        &mut prompt,
        &SecretCommand::Set { overwrite: false },
    )?;
    let vault = hl_secrets::load_vault(layout, &identity)?;
    let stored = vault.admin_value("API_TOKEN").expect("api token");
    assert_eq!(stored, "first-value");

    let mut prompt = ScriptedPrompt::new(vec![]);
    secret::run(layout, &mut prompt, &SecretCommand::List)?;
    let output = prompt.messages();
    assert!(output.contains("API_TOKEN"));
    assert!(!output.contains(stored));
    Ok(())
}

#[test]
fn admin_secret_rotate_requires_totp_and_replaces_value() -> Result<()> {
    let (env, identity) = initialized()?;
    let layout = env.layout();
    let mut vault = hl_secrets::VaultData::new();
    vault.set_admin("API_TOKEN", "first-value");
    hl_secrets::save_vault(layout, &identity, &vault)?;

    let mut invalid = ScriptedPrompt::new(vec![Reply::Select(0), Reply::Text("000000".into())]);
    assert!(secret::run(layout, &mut invalid, &SecretCommand::Rotate).is_err());

    let code = current_totp(&env, &identity)?;
    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(0),
        Reply::Text(code),
        Reply::Select(0),
        Reply::Select(0),
        Reply::Confirm(true),
    ]);
    secret::run(layout, &mut prompt, &SecretCommand::Rotate)?;

    let vault = hl_secrets::load_vault(layout, &identity)?;
    let after = vault.admin_value("API_TOKEN").expect("api token");
    assert_ne!(after, "first-value");
    assert!(prompt.messages().contains("New value for 'API_TOKEN'"));
    Ok(())
}

#[test]
fn secret_key_names_are_restricted() {
    for key in ["API_TOKEN", "_x1", "A", "a_b9"] {
        assert!(
            hl_cli::util::valid_secret_key(key),
            "{key} must be accepted"
        );
    }
    for key in ["", "1BAD", "BAD-KEY", "A B", "A=B", "NEW\nLINE"] {
        assert!(
            !hl_cli::util::valid_secret_key(key),
            "{key} must be rejected"
        );
    }
}

#[test]
fn admin_secret_set_rejects_invalid_key_names() -> Result<()> {
    let (env, identity) = initialized()?;
    let layout = env.layout();
    let code = current_totp(&env, &identity)?;
    let before = hl_secrets::load_vault(layout, &identity)?.admin.clone();

    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(0),
        Reply::Text(code),
        Reply::Text("BAD-KEY".into()),
    ]);
    let error = secret::run(
        layout,
        &mut prompt,
        &SecretCommand::Set { overwrite: false },
    )
    .expect_err("invalid key name must be rejected");
    assert!(
        prompt
            .messages()
            .contains("secret key must match [A-Za-z_][A-Za-z0-9_]*"),
        "prompt must report the key validation error: {}",
        prompt.messages()
    );
    assert!(
        error.to_string().contains("ran out of responses"),
        "validation must keep prompting until responses run out: {error}"
    );

    let vault = hl_secrets::load_vault(layout, &identity)?;
    assert!(vault.admin_value("BAD-KEY").is_none());
    assert_eq!(
        vault.admin.keys().collect::<Vec<_>>(),
        before.keys().collect::<Vec<_>>(),
        "rejected set must not mutate the vault"
    );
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
