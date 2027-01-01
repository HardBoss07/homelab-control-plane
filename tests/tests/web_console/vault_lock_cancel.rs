//! F-20: an aborted request future must not release the owned vault lock
//! while the blocking mutation that owns it is still running.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use homelab_tests::TestEnv;

use super::common::{ImageDeployer, context, web_state};

#[tokio::test]
async fn cancelled_request_keeps_vault_lock_until_blocking_mutation_ends() -> Result<()> {
    let env = TestEnv::new()?;
    let state = web_state(context(&env, Arc::new(ImageDeployer::default()))?);
    let lock = state.vault_lock_handle();
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let (finished_tx, finished_rx) = tokio::sync::oneshot::channel();

    let request_lock = Arc::clone(&lock);
    let request = tokio::spawn(async move {
        let guard = request_lock.lock_owned().await;
        let blocking = tokio::task::spawn_blocking(move || {
            let _guard = guard;
            let _ = started_tx.send(());
            let _ = release_rx.recv();
            let _ = finished_tx.send(());
        });
        let _ = blocking.await;
    });

    started_rx
        .await
        .context("blocking mutation did not start")?;
    request.abort();
    assert!(
        request.await.is_err(),
        "request task must be cancelled mid-mutation"
    );

    let second_lock = Arc::clone(&lock);
    let (acquired_tx, mut acquired_rx) = tokio::sync::oneshot::channel();
    let second = tokio::spawn(async move {
        let _guard = second_lock.lock_owned().await;
        let _ = acquired_tx.send(());
    });
    let blocked = tokio::time::timeout(Duration::from_millis(50), &mut acquired_rx).await;
    assert!(
        blocked.is_err(),
        "second acquirer must remain blocked while the blocking task holds the lock"
    );

    let _ = release_tx.send(());
    finished_rx
        .await
        .context("blocking mutation did not finish")?;

    let acquired = tokio::time::timeout(Duration::from_secs(1), &mut acquired_rx).await;
    assert!(
        acquired.is_ok(),
        "second acquirer must succeed after the blocking task releases the lock"
    );
    assert!(
        acquired.ok().and_then(Result::ok).is_some(),
        "second acquirer must receive the lock"
    );
    second.await?;
    Ok(())
}
