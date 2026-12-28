//! F-05 / F-22: private permissions for wizard transactions and daemon state.

use std::os::unix::fs::PermissionsExt;

use anyhow::Result;
use hl_ipc::DaemonState;
use hl_wizard::{
    WizardSession, journal_path, list_pending_transactions, resume_transaction, save_session,
};
use homelab_tests::TestEnv;

fn mode(path: &std::path::Path) -> Result<u32> {
    Ok(std::fs::metadata(path)?.permissions().mode() & 0o777)
}

#[test]
fn transaction_directory_and_journals_are_private() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let session = WizardSession::start_init("tx-01", 1_700_000_000);
    let path = save_session(layout, &session)?;

    assert_eq!(mode(&layout.transactions_dir())?, 0o700);
    assert_eq!(mode(&path)?, 0o600);
    assert!(
        !layout
            .transactions_dir()
            .join(format!(
                "{}.wizard.tmp.tmp",
                path.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or_default()
            ))
            .exists(),
        "atomic temp sibling must be renamed away"
    );

    // Tighten loose legacy permissions on load.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644))?;
    std::fs::set_permissions(
        &layout.transactions_dir(),
        std::fs::Permissions::from_mode(0o755),
    )?;
    let _ = resume_transaction(&path)?;
    assert_eq!(mode(&path)?, 0o600, "resume must tighten the journal");
    let pending = list_pending_transactions(layout)?;
    assert_eq!(pending.len(), 1);
    assert_eq!(
        mode(&layout.transactions_dir())?,
        0o700,
        "listing must tighten the transactions directory"
    );
    assert_eq!(
        journal_path(layout, &session),
        path,
        "journal path must stay stable"
    );
    Ok(())
}

#[test]
fn state_json_and_backup_are_private() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut state = DaemonState::default();
    state.mark_reconcile(10);
    state.save(layout)?;

    let primary = layout.state_path();
    let backup = primary.with_extension("json.bak");
    assert_eq!(mode(&primary)?, 0o600, "state.json must be 0600");
    assert_eq!(mode(&backup)?, 0o600, "state.json.bak must be 0600");

    std::fs::set_permissions(&primary, std::fs::Permissions::from_mode(0o644))?;
    std::fs::set_permissions(&backup, std::fs::Permissions::from_mode(0o644))?;
    let _ = DaemonState::load(layout)?;
    assert_eq!(mode(&primary)?, 0o600, "load must tighten state.json");
    assert_eq!(mode(&backup)?, 0o600, "load must tighten state.json.bak");
    Ok(())
}
