//! ACME challenge file pre-creation and ownership repair behavior.
//!
//! Traefik stores Let's Encrypt state in `acme.json` and refuses to start when
//! the file is world-readable or owned by root. The control plane pre-creates
//! the file at mode `0600` and repairs legacy root-owned copies.

use std::os::unix::fs::{MetadataExt, PermissionsExt};

use anyhow::Result;
use hl_core::{ACME_FILE_MODE, CoreError};
use homelab_tests::TestEnv;

fn mode_of(path: &std::path::Path) -> Result<u32> {
    Ok(std::fs::metadata(path)?.mode() & 0o777)
}

#[test]
fn ensure_base_dirs_creates_directory_but_not_acme_file() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    assert!(
        layout.acme_dir().is_dir(),
        "base dirs must still create the letsencrypt directory"
    );
    assert!(
        !layout.acme_file_path().exists(),
        "ensure_base_dirs must not pre-create acme.json; ensure_acme_file owns that"
    );
    Ok(())
}

#[test]
fn ensure_acme_file_creates_private_file() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    layout.ensure_acme_file()?;
    let path = layout.acme_file_path();
    assert!(path.is_file(), "ensure_acme_file must create acme.json");
    assert_eq!(
        mode_of(&path)?,
        ACME_FILE_MODE,
        "acme.json must be created at mode 0600"
    );
    Ok(())
}

#[test]
fn ensure_acme_file_is_idempotent() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    layout.ensure_acme_file()?;
    layout.ensure_acme_file()?;
    layout.ensure_acme_file()?;
    let path = layout.acme_file_path();
    assert!(path.is_file());
    assert_eq!(mode_of(&path)?, ACME_FILE_MODE);
    Ok(())
}

#[test]
fn ensure_acme_file_repairs_wrong_mode() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    // Simulate a legacy file left world-readable by an earlier run.
    std::fs::create_dir_all(layout.acme_dir())?;
    std::fs::write(layout.acme_file_path(), b"{}\n")?;
    std::fs::set_permissions(
        layout.acme_file_path(),
        std::fs::Permissions::from_mode(0o644),
    )?;
    assert_eq!(mode_of(&layout.acme_file_path())?, 0o644);

    layout.ensure_acme_file()?;
    assert_eq!(
        mode_of(&layout.acme_file_path())?,
        ACME_FILE_MODE,
        "a wrong-mode acme.json must be repaired to 0600"
    );
    Ok(())
}

#[test]
fn acme_ownership_error_names_exact_chown_command() -> Result<()> {
    // A root-owned file cannot be repaired by the unprivileged test process, so
    // the actionable error is asserted directly from the typed variant. The
    // fix command must hand the file back to the homelab user, which is the
    // only recovery that lets a later unprivileged run repair the file.
    let env = TestEnv::new()?;
    let layout = env.layout();
    let path = layout.acme_file_path();
    let error = CoreError::AcmeOwnership {
        path: path.clone(),
        fix: format!(
            "sudo chown {}:{} {}",
            hl_core::HOMELAB_USER,
            hl_core::HOMELAB_USER,
            path.display()
        ),
    };
    let message = error.to_string();
    assert!(
        message.contains("owned by root"),
        "the error must explain the ownership problem: {message}"
    );
    assert!(
        message.contains(&format!(
            "sudo chown {}:{} {}",
            hl_core::HOMELAB_USER,
            hl_core::HOMELAB_USER,
            path.display()
        )),
        "the error must surface the exact hand-back command: {message}"
    );
    Ok(())
}
