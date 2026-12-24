//! Doctor diagnostics separate a missing secret from an unreadable one.
//!
//! A missing key or vault points at initialization, while a permission error
//! must name the exact path, the effective user, the OS reason, and the
//! ownership fix without ever suggesting the secret be regenerated.

use anyhow::Result;
use hl_cli::commands::doctor::checks::{CheckStatus, check_identity, check_vault};
use hl_secrets::VaultIdentity;
use homelab_tests::TestEnv;

use crate::common::initialized;

#[test]
fn identity_check_suggests_init_only_for_a_missing_key() -> Result<()> {
    let env = TestEnv::new()?;
    let check = check_identity(env.layout());
    assert_eq!(check.status, CheckStatus::Fail);
    assert!(
        check.detail.contains("does not exist"),
        "a missing key must be reported as missing: {}",
        check.detail
    );
    assert!(
        check.detail.contains("hl-cli init"),
        "a missing key must point at initialization: {}",
        check.detail
    );
    Ok(())
}

#[test]
fn identity_check_reports_permission_denied_without_an_init_hint() -> Result<()> {
    // Root bypasses DAC checks, so an unreadable key only reproduces for
    // unprivileged invocations, which is how the suite runs.
    if hl_core::process_is_root() {
        return Ok(());
    }
    let env = TestEnv::new()?;
    let identity = VaultIdentity::generate();
    hl_cli::identity::save_identity(env.layout(), &identity)?;
    let path = hl_cli::identity::plain_identity_path(env.layout());
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000))?;

    let check = check_identity(env.layout());
    assert_eq!(check.status, CheckStatus::Fail);
    assert!(
        check.detail.contains(&path.display().to_string()),
        "the exact path must appear: {}",
        check.detail
    );
    assert!(
        check.detail.contains("Permission denied"),
        "the exact OS reason must appear: {}",
        check.detail
    );
    assert!(
        check.detail.contains("sudo -u homelab hl-cli doctor"),
        "the fix must name the service account: {}",
        check.detail
    );
    assert!(
        !check.detail.contains("hl-cli init") && !check.detail.contains("bootstrap"),
        "an unreadable key must never suggest regenerating it: {}",
        check.detail
    );
    Ok(())
}

#[test]
fn vault_check_reports_a_missing_vault_as_uninitialized() -> Result<()> {
    let (env, _identity) = initialized()?;
    std::fs::remove_file(env.layout().vault_path())?;
    let check = check_vault(env.layout());
    assert_eq!(check.status, CheckStatus::Fail);
    assert!(
        check.detail.contains("does not exist") && check.detail.contains("hl-cli init"),
        "a missing vault must point at initialization: {}",
        check.detail
    );
    Ok(())
}

#[test]
fn vault_check_reports_permission_denied_without_an_init_hint() -> Result<()> {
    if hl_core::process_is_root() {
        return Ok(());
    }
    let (env, _identity) = initialized()?;
    let path = env.layout().vault_path();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000))?;

    let check = check_vault(env.layout());
    assert_eq!(check.status, CheckStatus::Fail);
    assert!(
        check.detail.contains("Permission denied"),
        "the exact OS reason must appear: {}",
        check.detail
    );
    assert!(
        check.detail.contains("sudo -u homelab hl-cli doctor"),
        "the fix must name the service account: {}",
        check.detail
    );
    assert!(
        !check.detail.contains("hl-cli init") && !check.detail.contains("bootstrap"),
        "an unreadable vault must never suggest regenerating it: {}",
        check.detail
    );
    Ok(())
}
