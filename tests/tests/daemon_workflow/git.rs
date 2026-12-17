//! Daemon local-build checkout validation and detached HEAD behavior.

use anyhow::{Result, bail};
use homelab_d::DaemonError;
use homelab_tests::{TestEnv, git_commit, git_head, git_head_is_detached, init_git_repo};

#[tokio::test]
async fn daemon_checkout_rejects_empty_whitespace_and_flag_like_revisions() -> Result<()> {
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
        let error = match homelab_d::checkout(layout, "web_app", commit).await {
            Ok(()) => bail!("commit string {commit:?} must be rejected"),
            Err(error) => error,
        };
        let message = match &error {
            DaemonError::Git(message) => message,
            other => bail!("expected Git error for {commit:?}, got {other:?}"),
        };
        assert!(
            message.contains(expected),
            "unexpected error for {commit:?}: {message}"
        );
    }

    assert_eq!(std::fs::read_dir(&source_dir)?.count(), 0);
    Ok(())
}

#[tokio::test]
async fn daemon_checkout_checks_out_first_commit_detached_head() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let source_dir = layout.stack_source_dir("web_app");
    init_git_repo(&source_dir)?;

    let first = git_commit(&source_dir, "app.txt", "one\n", "first")?;
    let second = git_commit(&source_dir, "app.txt", "two\n", "second")?;
    assert_ne!(first, second);
    assert_eq!(git_head(&source_dir)?, second);

    homelab_d::checkout(layout, "web_app", &first).await?;
    assert_eq!(git_head(&source_dir)?, first);
    assert!(
        git_head_is_detached(&source_dir)?,
        "checkout must detach HEAD at the resolved commit"
    );
    assert_eq!(
        std::fs::read_to_string(source_dir.join("app.txt"))?.trim(),
        "one"
    );
    Ok(())
}
