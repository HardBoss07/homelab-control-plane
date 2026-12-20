use std::sync::Arc;

use anyhow::Result;
use homelab_d::DaemonContext;
use homelab_tests::TestEnv;

use super::common::{RecordingDeployer, test_manifest};

#[tokio::test]
async fn manifest_refresh_skips_unchanged_file_and_reloads_edits() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut manifest = test_manifest(false);
    manifest.node.domain = "first.example".to_owned();
    std::fs::write(layout.manifest_path(), manifest.to_toml_string()?)?;

    let context = DaemonContext::new(
        layout.clone(),
        test_manifest(false),
        Arc::new(RecordingDeployer::default()),
    )?;

    assert!(
        context.refresh_manifest().await,
        "first pass must load the edited manifest"
    );
    let loaded = context.manifest_snapshot().await;
    assert_eq!(loaded.node.domain, "first.example");

    assert!(
        !context.refresh_manifest().await,
        "unchanged mtime and size must skip reparsing"
    );
    assert!(
        Arc::ptr_eq(&loaded, &context.manifest_snapshot().await),
        "skipped refresh must keep the same manifest allocation"
    );

    manifest.node.domain = "second-longer.example".to_owned();
    std::fs::write(layout.manifest_path(), manifest.to_toml_string()?)?;
    assert!(
        context.refresh_manifest().await,
        "changed manifest must reload"
    );
    let reloaded = context.manifest_snapshot().await;
    assert_eq!(reloaded.node.domain, "second-longer.example");
    assert!(!Arc::ptr_eq(&loaded, &reloaded));
    Ok(())
}

#[tokio::test]
async fn manifest_refresh_keeps_cached_manifest_on_corrupt_or_missing_file() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout();
    let mut manifest = test_manifest(false);
    manifest.node.domain = "first.example".to_owned();
    std::fs::write(layout.manifest_path(), manifest.to_toml_string()?)?;

    let context = DaemonContext::new(
        layout.clone(),
        test_manifest(false),
        Arc::new(RecordingDeployer::default()),
    )?;
    assert!(context.refresh_manifest().await);
    let loaded = context.manifest_snapshot().await;
    assert_eq!(loaded.node.domain, "first.example");

    std::fs::write(layout.manifest_path(), "this is not valid toml [")?;
    assert!(
        !context.refresh_manifest().await,
        "corrupt manifest must not replace the cached copy"
    );
    assert!(Arc::ptr_eq(&loaded, &context.manifest_snapshot().await));

    std::fs::remove_file(layout.manifest_path())?;
    assert!(
        !context.refresh_manifest().await,
        "missing manifest must not replace the cached copy"
    );
    assert!(Arc::ptr_eq(&loaded, &context.manifest_snapshot().await));
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 1)]
async fn manifest_refresh_concurrent_updates_complete_on_one_worker() -> Result<()> {
    let env = TestEnv::new()?;
    let layout = env.layout().clone();
    let mut manifest = test_manifest(false);
    manifest.node.domain = "initial.example".to_owned();
    std::fs::write(layout.manifest_path(), manifest.to_toml_string()?)?;

    let context = Arc::new(DaemonContext::new(
        layout.clone(),
        test_manifest(false),
        Arc::new(RecordingDeployer::default()),
    )?);

    let writer = {
        let path = layout.manifest_path();
        let mut updated = test_manifest(false);
        updated.node.domain = "concurrent-update.example".to_owned();
        let text = updated.to_toml_string()?;
        std::thread::spawn(move || std::fs::write(path, text))
    };
    let (_first, _second) = tokio::join!(context.refresh_manifest(), context.refresh_manifest());
    let write_result = writer
        .join()
        .map_err(|_| anyhow::anyhow!("manifest writer thread panicked"))?;
    write_result?;

    // A final pass observes the rewritten file even when both concurrent calls
    // raced the writer, so the cache converges without a deadlock.
    let _ = context.refresh_manifest().await;
    let converged = context.manifest_snapshot().await;
    assert_eq!(converged.node.domain, "concurrent-update.example");
    Ok(())
}
