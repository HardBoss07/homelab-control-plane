//! Service account resolution for container user mappings.
//!
//! The `homelab` account drives every uid and gid mapping in the compose
//! overrides. A missing account must fail loudly with the account name and
//! the `useradd` remediation hint, never a fabricated uid/gid pair.

use anyhow::Result;
use hl_core::{HOMELAB_USER, homelab_uid_gid, homelab_uid_gid_with, user_uid_gid};

#[test]
fn injected_lookup_resolves_the_service_account() -> Result<()> {
    let resolved = homelab_uid_gid_with(|name| {
        assert_eq!(
            name, HOMELAB_USER,
            "the lookup must target the service account"
        );
        Some((1000, 1000))
    })?;
    assert_eq!(resolved, (1000, 1000));
    Ok(())
}

#[test]
fn missing_account_fails_loudly_with_a_remediation_hint() {
    let error = homelab_uid_gid_with(|_| None).expect_err("a missing account must fail");
    let message = error.to_string();
    assert!(
        message.contains(HOMELAB_USER),
        "the error must name the missing account: {message}"
    );
    assert!(
        message.contains("useradd --system"),
        "the error must carry the account creation hint: {message}"
    );
}

#[test]
fn resolver_agrees_with_the_host_user_database() {
    match user_uid_gid(HOMELAB_USER) {
        Some((uid, gid)) => {
            let resolved = homelab_uid_gid().expect("the host account resolves");
            assert_eq!(resolved, (uid, gid));
        }
        None => {
            homelab_uid_gid().expect_err("a missing account must fail loudly");
        }
    }
}
