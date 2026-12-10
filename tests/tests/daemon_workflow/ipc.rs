use std::sync::Arc;

use anyhow::{Result, bail};
use homelab_d::{AuditKind, AuditLogger, DaemonContext, DaemonState, IpcRequest, IpcResponse, ipc};
use homelab_tests::TestEnv;

use crate::common::{RecordingDeployer, test_manifest};

#[tokio::test]
async fn ipc_status_query_and_reconcile_trigger() -> Result<()> {
    let env = TestEnv::new()?;
    let deployer = Arc::new(RecordingDeployer::default());
    let context = Arc::new(DaemonContext::new(
        env.layout().clone(),
        test_manifest(false),
        deployer,
    )?);

    let (server, client) = tokio::io::duplex(8_192);
    let serving = tokio::spawn(ipc::serve_stream(Arc::clone(&context), server));
    let response = ipc::request(client, &IpcRequest::Status).await?;
    serving.await??;
    match response {
        IpcResponse::Status { state } => assert!(state.last_reconcile.is_none()),
        other => bail!("unexpected status response: {other:?}"),
    }

    let (server, client) = tokio::io::duplex(8_192);
    let serving = tokio::spawn(ipc::serve_stream(Arc::clone(&context), server));
    let response = ipc::request(client, &IpcRequest::Reconcile).await?;
    serving.await??;
    match response {
        IpcResponse::Reconcile { summary } => {
            assert!(summary.local_repaired);
            assert_eq!(summary.dns_changes, 0);
        }
        other => bail!("unexpected reconcile response: {other:?}"),
    }

    assert!(env.layout().traefik_dynamic_path().is_file());
    let state = DaemonState::load(env.layout())?;
    assert!(state.last_reconcile.is_some());
    let audit = AuditLogger::for_layout(env.layout()).read_all()?;
    assert!(
        audit
            .iter()
            .any(|event| event.kind == AuditKind::DriftRepair)
    );
    Ok(())
}
