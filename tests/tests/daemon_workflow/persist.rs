//! Concurrent daemon state persistence and failed-save recovery.

use std::sync::Arc;

use anyhow::Result;
use homelab_d::{DaemonContext, DaemonState};
use homelab_tests::TestEnv;

use crate::common::{RecordingDeployer, test_manifest};

fn context(env: &TestEnv) -> Result<Arc<DaemonContext>> {
    Ok(Arc::new(
        DaemonContext::new(
            env.layout().clone(),
            test_manifest(false),
            Arc::new(RecordingDeployer::default()),
        )?
        .use_ephemeral_secrets(),
    ))
}

fn join_error(error: tokio::task::JoinError) -> anyhow::Error {
    anyhow::anyhow!("state task failed: {error}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_state_mutations_persist_the_latest_snapshot() -> Result<()> {
    let env = TestEnv::new()?;
    let context = context(&env)?;
    let mut tasks = Vec::new();
    for index in 0..16 {
        let context = Arc::clone(&context);
        tasks.push(tokio::spawn(async move {
            let name = format!("stack-{index:02}");
            context.mark_update(&name, 1_700_000_000 + index).await
        }));
    }
    let reconcile = {
        let context = Arc::clone(&context);
        tokio::spawn(async move { context.mark_reconcile(1_700_000_100).await })
    };
    let backup = {
        let context = Arc::clone(&context);
        tokio::spawn(async move { context.mark_backup(1_700_000_200).await })
    };
    let verify = {
        let context = Arc::clone(&context);
        tokio::spawn(async move { context.mark_verify(1_700_000_300, 7).await })
    };
    let observer = {
        let context = Arc::clone(&context);
        tokio::spawn(async move {
            for _ in 0..64 {
                let _ = context.state_snapshot().await;
                tokio::task::yield_now().await;
            }
        })
    };
    for task in tasks {
        task.await.map_err(join_error)??;
    }
    reconcile.await.map_err(join_error)??;
    backup.await.map_err(join_error)??;
    verify.await.map_err(join_error)??;
    observer.await.map_err(join_error)?;
    let memory = context.state_snapshot().await;
    assert_eq!(memory.last_reconcile, Some(1_700_000_100));
    assert_eq!(memory.last_backup, Some(1_700_000_200));
    assert_eq!(memory.last_verify, Some(1_700_000_300));
    assert_eq!(memory.verified_snapshots, Some(7));
    for index in 0..16 {
        let name = format!("stack-{index:02}");
        assert_eq!(memory.last_update(&name), Some(1_700_000_000 + index));
    }
    let disk = DaemonState::load(env.layout())?;
    assert_eq!(
        disk, memory,
        "disk state must match the latest serialized snapshot"
    );
    let runtime = env.layout().runtime_dir();
    assert!(!runtime.join("state.json.tmp").exists());
    assert!(!runtime.join("state.json.bak.tmp").exists());
    Ok(())
}

#[tokio::test]
async fn failed_state_save_does_not_advance_persisted_revision() -> Result<()> {
    let env = TestEnv::new()?;
    let context = context(&env)?;
    let state_path = env.layout().state_path();
    std::fs::create_dir(&state_path)?;
    let failed = context.mark_reconcile(10).await;
    assert!(failed.is_err(), "saving over a directory must fail");
    let memory = context.state_snapshot().await;
    assert_eq!(
        memory.last_reconcile,
        Some(10),
        "in-memory mutation stays visible after persistence failure"
    );
    std::fs::remove_dir(&state_path)?;
    context.mark_backup(20).await?;
    let memory = context.state_snapshot().await;
    assert_eq!(memory.last_reconcile, Some(10));
    assert_eq!(memory.last_backup, Some(20));
    let disk = DaemonState::load(env.layout())?;
    assert_eq!(
        disk, memory,
        "the next successful save must persist the failed revision too"
    );
    assert!(!env.layout().runtime_dir().join("state.json.tmp").exists());
    Ok(())
}
