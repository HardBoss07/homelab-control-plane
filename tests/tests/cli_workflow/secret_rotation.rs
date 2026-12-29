use anyhow::Result;
use hl_cli::cli::SecretCommand;
use hl_cli::commands::secret;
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
fn admin_secret_set_without_overwrite_rejects_existing_key() -> Result<()> {
    let (env, identity) = initialized()?;
    let layout = env.layout();
    let mut vault = hl_secrets::VaultData::new();
    vault.set_admin("API_TOKEN", "first-value");
    hl_secrets::save_vault(layout, &identity, &vault)?;
    let code = current_totp(&env, &identity)?;

    let mut rejected = ScriptedPrompt::new(vec![
        Reply::Select(0),
        Reply::Text(code),
        Reply::Text("API_TOKEN".into()),
    ]);
    assert!(
        secret::run(
            layout,
            &mut rejected,
            &SecretCommand::Set { overwrite: false }
        )
        .is_err()
    );
    let vault = hl_secrets::load_vault(layout, &identity)?;
    assert_eq!(vault.admin_value("API_TOKEN"), Some("first-value"));
    Ok(())
}

#[test]
fn admin_secret_set_overwrite_replaces_existing_value() -> Result<()> {
    let (env, identity) = initialized()?;
    let layout = env.layout();
    let mut vault = hl_secrets::VaultData::new();
    vault.set_admin("API_TOKEN", "first-value");
    hl_secrets::save_vault(layout, &identity, &vault)?;
    let code = current_totp(&env, &identity)?;

    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(0),
        Reply::Text(code),
        Reply::Text("API_TOKEN".into()),
        Reply::Password("second-value".into()),
    ]);
    secret::run(layout, &mut prompt, &SecretCommand::Set { overwrite: true })?;
    let vault = hl_secrets::load_vault(layout, &identity)?;
    assert_eq!(vault.admin_value("API_TOKEN"), Some("second-value"));
    assert!(!prompt.messages().contains("second-value"));
    Ok(())
}

#[test]
fn admin_secret_rotate_can_decline_generated_value_without_saving() -> Result<()> {
    let (env, identity) = initialized()?;
    let layout = env.layout();
    let mut vault = hl_secrets::VaultData::new();
    vault.set_admin("API_TOKEN", "first-value");
    hl_secrets::save_vault(layout, &identity, &vault)?;
    let code = current_totp(&env, &identity)?;

    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(0),
        Reply::Text(code),
        Reply::Select(0),
        Reply::Select(0),
        Reply::Confirm(false),
    ]);
    secret::run(layout, &mut prompt, &SecretCommand::Rotate)?;
    let vault = hl_secrets::load_vault(layout, &identity)?;
    assert_eq!(vault.admin_value("API_TOKEN"), Some("first-value"));
    assert_eq!(
        prompt
            .messages()
            .matches("New value for 'API_TOKEN'")
            .count(),
        1
    );
    Ok(())
}

#[test]
fn admin_secret_rotate_accepts_manual_value_with_confirmation() -> Result<()> {
    let (env, identity) = initialized()?;
    let layout = env.layout();
    let mut vault = hl_secrets::VaultData::new();
    vault.set_admin("API_TOKEN", "first-value");
    hl_secrets::save_vault(layout, &identity, &vault)?;
    let code = current_totp(&env, &identity)?;

    let mut prompt = ScriptedPrompt::new(vec![
        Reply::Select(0),
        Reply::Text(code),
        Reply::Select(0),
        Reply::Select(1),
        Reply::Password("mismatch".into()),
        Reply::Password("other".into()),
        Reply::Password("manual-value".into()),
        Reply::Password("manual-value".into()),
    ]);
    secret::run(layout, &mut prompt, &SecretCommand::Rotate)?;
    let vault = hl_secrets::load_vault(layout, &identity)?;
    assert_eq!(vault.admin_value("API_TOKEN"), Some("manual-value"));
    assert!(!prompt.messages().contains("manual-value"));
    Ok(())
}
