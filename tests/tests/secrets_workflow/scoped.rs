use anyhow::Result;
use hl_secrets::{VaultIdentity, save_vault, with_admin_secret, with_stack_secret};
use homelab_tests::TestEnv;

use super::common::sample_vault;

#[test]
fn scoped_helpers_decrypt_per_operation() -> Result<()> {
    let env = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    std::fs::write(
        env.layout().secrets_dir().join("identity.key"),
        identity.secret_key().as_bytes(),
    )?;
    save_vault(env.layout(), &identity, &sample_vault())?;

    let admin = with_admin_secret(env.layout(), "cf_api_token", |value| {
        Ok(value.as_str().to_owned())
    })?;
    assert_eq!(admin, "admin-token");

    let stack = with_stack_secret(env.layout(), "web_app", "JWT_SECRET", |value| {
        Ok(value.as_str().to_owned())
    })?;
    assert_eq!(stack, "jwt-value");

    assert!(with_admin_secret(env.layout(), "missing", |_| Ok(false)).is_err());
    Ok(())
}

#[test]
fn scoped_helpers_fail_without_an_identity_file() -> Result<()> {
    let env = TestEnv::new()?;
    let missing = std::env::var_os("CREDENTIALS_DIRECTORY")
        .map(|dir| std::path::PathBuf::from(dir).join("age-identity").is_file())
        .unwrap_or(false);
    if missing {
        return Ok(());
    }
    assert!(with_admin_secret(env.layout(), "k", |_| Ok(())).is_err());
    Ok(())
}
