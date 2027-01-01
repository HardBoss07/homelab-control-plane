use anyhow::Result;
use hl_secrets::{SecretsError, VaultIdentity, save_vault, with_admin_secret, with_stack_secret};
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
    const CHILD_ENV: &str = "HL_SCOPED_NO_IDENTITY_CHILD";
    if std::env::var_os(CHILD_ENV).is_none() {
        let exe = std::env::current_exe()?;
        let status = std::process::Command::new(exe)
            .args([
                "--exact",
                "scoped::scoped_helpers_fail_without_an_identity_file",
                "--nocapture",
            ])
            .env(CHILD_ENV, "1")
            .env_remove("CREDENTIALS_DIRECTORY")
            .status()?;
        assert!(
            status.success(),
            "isolated missing-identity test failed with {status}"
        );
        return Ok(());
    }

    let env = TestEnv::new()?;
    let expected_identity = env.layout().secrets_dir().join("identity.key");
    let admin_error = with_admin_secret(env.layout(), "k", |_| Ok(()))
        .expect_err("missing identity must fail the admin helper");
    match admin_error {
        SecretsError::Io { path, source } => {
            assert_eq!(path, expected_identity);
            assert_eq!(source.kind(), std::io::ErrorKind::NotFound);
        }
        other => anyhow::bail!("expected identity Io error, got {other:?}"),
    }
    let stack_error = with_stack_secret(env.layout(), "web_app", "k", |_| Ok(()))
        .expect_err("missing identity must fail the stack helper");
    assert!(
        matches!(stack_error, SecretsError::Io { ref path, .. } if path == &expected_identity),
        "unexpected stack helper error: {stack_error:?}"
    );
    Ok(())
}
