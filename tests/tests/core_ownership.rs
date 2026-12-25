//! Ownership handoff helpers stay inert for unprivileged invocations.
//!
//! The control plane hands files to the `homelab` service account only when
//! the invoking process is root. Unprivileged runs, which is how the test
//! suite executes, must keep the invoking user's ownership and leave the
//! secret mode enforcement untouched.

use std::os::unix::fs::{MetadataExt, PermissionsExt};

use anyhow::Result;
use hl_core::{
    PathLayout, atomic_write_secret, atomic_write_secret_unmanaged, atomic_write_str,
    atomic_write_unmanaged, chown_handoff, create_dir_handoff, handoff_owner, handoff_tree,
    process_is_root,
};
use homelab_tests::TestEnv;

/// The invoking user's ownership, taken from the temp root the suite created.
fn caller_uid(layout: &PathLayout) -> Result<u32> {
    Ok(std::fs::metadata(layout.root())?.uid())
}

#[test]
fn handoff_owner_is_inert_for_unprivileged_runs() -> Result<()> {
    // The handoff target only exists for root invocations, so the strict
    // assertion holds when the suite runs unprivileged.
    if process_is_root() {
        return Ok(());
    }
    assert!(
        handoff_owner()?.is_none(),
        "no account lookup should happen for unprivileged runs"
    );
    Ok(())
}

#[test]
fn atomic_writes_keep_caller_ownership_and_secret_modes() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let expected_uid = caller_uid(layout)?;

    let plain = layout.runtime_dir().join("state.json");
    atomic_write_str(&plain, "{}")?;
    let plain_meta = std::fs::metadata(&plain)?;
    assert_eq!(
        plain_meta.uid(),
        expected_uid,
        "unprivileged writes keep caller ownership"
    );

    let secret = layout.secrets_dir().join("identity.key");
    atomic_write_secret(&secret, b"AGE-SECRET-KEY-1")?;
    let secret_meta = std::fs::metadata(&secret)?;
    assert_eq!(secret_meta.uid(), expected_uid);
    assert_eq!(
        secret_meta.permissions().mode() & 0o777,
        0o600,
        "materialized secrets stay 0600"
    );

    let unmanaged = layout.runtime_dir().join("unmanaged.txt");
    atomic_write_unmanaged(&unmanaged, b"keep me")?;
    assert_eq!(std::fs::metadata(&unmanaged)?.uid(), expected_uid);

    let unmanaged_secret = layout.runtime_dir().join("unmanaged-secret.key");
    atomic_write_secret_unmanaged(&unmanaged_secret, b"AGE-SECRET-KEY-1")?;
    let unmanaged_meta = std::fs::metadata(&unmanaged_secret)?;
    assert_eq!(unmanaged_meta.uid(), expected_uid);
    assert_eq!(unmanaged_meta.permissions().mode() & 0o777, 0o600);
    Ok(())
}

#[test]
fn directory_and_tree_handoffs_stay_inert_for_unprivileged_runs() -> Result<()> {
    if process_is_root() {
        return Ok(());
    }
    let env = TestEnv::new()?;
    let layout = env.layout();
    let expected_uid = caller_uid(layout)?;

    let nested = layout.runtime_dir().join("handoff/nested");
    create_dir_handoff(&nested)?;
    assert!(nested.is_dir());
    assert_eq!(std::fs::metadata(&nested)?.uid(), expected_uid);

    let tree = layout.runtime_dir().join("handoff-tree");
    std::fs::create_dir_all(tree.join("child"))?;
    std::fs::write(tree.join("child/file.txt"), b"data")?;
    chown_handoff(&tree)?;
    handoff_tree(&tree)?;
    assert_eq!(std::fs::metadata(&tree)?.uid(), expected_uid);
    assert_eq!(
        std::fs::metadata(tree.join("child/file.txt"))?.uid(),
        expected_uid,
        "unprivileged tree handoffs must not alter ownership"
    );
    Ok(())
}

#[test]
fn handoff_tree_re_owns_symlinks_without_following_them() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let caller = caller_uid(layout)?;
    let tree = layout.runtime_dir().join("handoff-symlink");
    let outside = layout.runtime_dir().join("outside-target");
    std::fs::create_dir_all(&tree)?;
    std::fs::create_dir_all(&outside)?;
    let outside_file = outside.join("data.txt");
    std::fs::write(&outside_file, b"data")?;
    let link = tree.join("linked-dir");
    std::os::unix::fs::symlink(&outside, &link)?;

    let expected_link_uid = match handoff_owner()? {
        Some((uid, _)) => uid,
        None => caller,
    };
    handoff_tree(&tree)?;

    let link_meta = std::fs::symlink_metadata(&link)?;
    assert!(
        link_meta.file_type().is_symlink(),
        "the symlink must remain a symlink"
    );
    assert_eq!(
        link_meta.uid(),
        expected_link_uid,
        "the symlink itself must be re-owned without following"
    );
    assert_eq!(
        std::fs::symlink_metadata(&outside)?.uid(),
        caller,
        "the symlink target directory must never be chowned"
    );
    assert_eq!(
        std::fs::symlink_metadata(&outside_file)?.uid(),
        caller,
        "files behind a symlinked directory must never be chowned"
    );
    Ok(())
}
