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
