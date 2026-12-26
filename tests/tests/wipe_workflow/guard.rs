//! Path safety and confirmation guards for the wipe command.

use std::path::Path;

use anyhow::Result;
use hl_cli::wipe::{
    WipeError, WipeOptions, build_plan, execute, validate_delete_target, validate_root,
};
use homelab_tests::TestEnv;

use super::common::{MockHost, TestPrompt, populated_tree};

#[test]
fn path_guard_rejects_protected_targets() -> Result<()> {
    let env = TestEnv::new()?;
    let root = env.layout().root();

    for target in [
        Path::new("/").to_path_buf(),
        Path::new("/srv").to_path_buf(),
        root.to_path_buf(),
        root.join("deploy"),
        root.join("deploy/core-ingress"),
        root.parent().expect("root has a parent").to_path_buf(),
    ] {
        assert!(
            validate_delete_target(&target, root).is_err(),
            "guard accepted {}",
            target.display()
        );
    }

    assert!(validate_delete_target(&root.join("config"), root).is_ok());
    assert!(validate_delete_target(Path::new("/run/homelab-d"), root).is_ok());
    assert!(validate_delete_target(Path::new("/tmp/not-the-control-plane"), root).is_err());
    Ok(())
}

#[test]
fn root_guard_rejects_system_directories() -> Result<()> {
    let env = TestEnv::new()?;
    let root = env.layout().root();
    assert!(validate_root(root).is_ok());
    assert!(root.components().count() >= 3);
    let mut bad_roots = [
        "/",
        "/srv",
        "/etc",
        "/etc/systemd",
        "/etc/credstore.encrypted",
        "/usr",
        "/usr/local",
        "/var",
        "/home",
        "/root",
        "/boot",
        "/opt",
        "/mnt",
        "/media",
        "/tmp",
    ]
    .into_iter()
    .map(std::path::PathBuf::from)
    .collect::<Vec<_>>();
    bad_roots.push(root.join("deploy"));
    bad_roots.push(root.join("deploy/core-ingress"));
    for bad in &bad_roots {
        assert!(
            validate_root(bad).is_err(),
            "root guard accepted {}",
            bad.display()
        );
        let layout = hl_core::PathLayout::new(bad);
        let host = MockHost::default();
        assert!(
            build_plan(&layout, &WipeOptions::default(), &host).is_err(),
            "build_plan accepted root {}",
            bad.display()
        );
        assert!(host.mutations.is_empty());
    }
    Ok(())
}

#[test]
fn wrong_phrase_fails_with_zero_deletions() -> Result<()> {
    let env = TestEnv::new()?;
    populated_tree(env.layout().root())?;
    let root = env.layout().root().to_path_buf();
    let mut host = MockHost::default();
    let plan = build_plan(env.layout(), &WipeOptions::default(), &host)?;
    let options = WipeOptions {
        confirm: Some("WIPE something-else".to_owned()),
        acknowledged: true,
        ..WipeOptions::default()
    };

    let error = execute(&plan, &options, &mut host).expect_err("phrase must match");
    assert!(matches!(error, WipeError::ConfirmationMismatch { .. }));
    assert!(host.mutations.is_empty());
    assert!(root.join("config/homelab.toml").exists());
    assert!(root.join("secrets/vault.age").exists());
    Ok(())
}

#[test]
fn missing_acknowledgment_fails_with_zero_deletions() -> Result<()> {
    let env = TestEnv::new()?;
    populated_tree(env.layout().root())?;
    let root = env.layout().root().to_path_buf();
    let mut host = MockHost::default();
    let plan = build_plan(env.layout(), &WipeOptions::default(), &host)?;
    let options = WipeOptions {
        confirm: Some(plan.confirmation_phrase.clone()),
        acknowledged: false,
        ..WipeOptions::default()
    };

    let error = execute(&plan, &options, &mut host).expect_err("acknowledgment is required");
    assert!(matches!(error, WipeError::MissingAcknowledgement));
    assert!(host.mutations.is_empty());
    assert!(root.join("config/homelab.toml").exists());
    Ok(())
}

#[tokio::test]
async fn non_interactive_run_without_flags_is_rejected() -> Result<()> {
    let env = TestEnv::new()?;
    populated_tree(env.layout().root())?;
    let mut host = MockHost::default();
    let mut prompt = TestPrompt::default();

    let error = hl_cli::wipe::run(env.layout(), &mut prompt, WipeOptions::default(), &mut host)
        .await
        .expect_err("non-interactive runs need explicit flags");
    assert!(matches!(error, WipeError::NonInteractive));
    assert!(host.mutations.is_empty());
    Ok(())
}

#[tokio::test]
async fn interactive_cancellation_keeps_everything() -> Result<()> {
    let env = TestEnv::new()?;
    populated_tree(env.layout().root())?;
    let root = env.layout().root().to_path_buf();
    let mut host = MockHost::default();
    let mut prompt = TestPrompt::interactive();
    prompt.texts.push_back("WIPE node-a".to_owned());
    prompt.confirms.push_back(false);

    let error = hl_cli::wipe::run(env.layout(), &mut prompt, WipeOptions::default(), &mut host)
        .await
        .expect_err("final confirmation was declined");
    assert!(matches!(error, WipeError::Cancelled));
    assert!(host.mutations.is_empty());
    assert!(root.join("config/homelab.toml").exists());
    Ok(())
}
