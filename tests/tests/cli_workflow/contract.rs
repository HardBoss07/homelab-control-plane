//! CLI error exit codes and local rollback checkout validation.

use std::path::PathBuf;

use anyhow::{Result, bail};
use hl_cli::commands::apply::checkout_commit;
use hl_cli::error::CliError;
use hl_ipc::{IpcError, IpcFailure, StorageError};
use homelab_tests::TestEnv;

#[test]
fn cli_error_exit_codes_cover_ipc_and_storage_failures() {
    let ipc = CliError::from(IpcError::Reported {
        source: IpcFailure::Operation {
            detail: "boom".to_owned(),
        },
    });
    assert_eq!(ipc.exit_code(), 2);

    let storage = CliError::from(StorageError::Io {
        path: PathBuf::from("/srv/homelab/runtime/state.json"),
        source: std::io::Error::other("disk full"),
    });
    assert_eq!(storage.exit_code(), 1);
}

#[tokio::test]
async fn checkout_commit_rejects_empty_whitespace_and_flag_like_revisions() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let source_dir = layout.stack_source_dir("web_app");
    std::fs::create_dir_all(&source_dir)?;

    let cases = [
        ("", "requires a recorded commit"),
        ("   ", "requires a recorded commit"),
        ("\t\n", "requires a recorded commit"),
        ("-b", "not a valid git revision"),
        ("--orphan", "not a valid git revision"),
        ("main branch", "not a valid git revision"),
    ];

    for (commit, expected) in cases {
        let error = match checkout_commit(layout, "web_app", commit).await {
            Ok(()) => bail!("commit string {commit:?} must be rejected"),
            Err(error) => error,
        };
        let message = format!("{error:#}");
        assert!(
            message.contains(expected),
            "unexpected error for {commit:?}: {message}"
        );
    }

    assert_eq!(std::fs::read_dir(&source_dir)?.count(), 0);
    Ok(())
}
