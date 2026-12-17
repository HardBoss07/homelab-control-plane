//! Request framing over tokio duplex streams.

use anyhow::{Context, Result, bail};
use hl_ipc::{DaemonState, IpcError, IpcFailure, IpcRequest, IpcResponse};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, WriteHalf};

async fn read_request(stream: DuplexStream) -> Result<(IpcRequest, WriteHalf<DuplexStream>)> {
    let (reader, writer) = tokio::io::split(stream);
    let mut lines = BufReader::new(reader).lines();
    let line = lines
        .next_line()
        .await?
        .context("client did not send a request line")?;
    let request = serde_json::from_str(&line)?;
    Ok((request, writer))
}

async fn write_line(mut writer: WriteHalf<DuplexStream>, line: &str) -> Result<()> {
    writer.write_all(line.as_bytes()).await?;
    writer.write_all(b"\n").await?;
    writer.flush().await?;
    Ok(())
}

#[tokio::test]
async fn request_round_trips_status_over_duplex() -> Result<()> {
    let state = DaemonState {
        last_reconcile: Some(9),
        ..DaemonState::default()
    };
    let expected = IpcResponse::Status {
        state: state.clone(),
    };
    let (server, client) = tokio::io::duplex(8_192);
    let serving = tokio::spawn(async move {
        let (request, writer) = read_request(server).await?;
        assert_eq!(request, IpcRequest::Status);
        let line = serde_json::to_string(&IpcResponse::Status { state })?;
        write_line(writer, &line).await?;
        Ok::<_, anyhow::Error>(())
    });

    let response = hl_ipc::request(client, &IpcRequest::Status).await?;
    serving.await??;
    assert_eq!(response, expected);
    Ok(())
}

#[tokio::test]
async fn request_round_trips_deploy_over_duplex() -> Result<()> {
    let record = hl_ipc::DeploymentRecord {
        image: "ghcr.io/example/web-app:latest".to_owned(),
        digest: "sha256:abc".to_owned(),
        timestamp: 11,
        trigger: hl_ipc::TriggerSource::Manual,
    };
    let expected = IpcResponse::Deployed {
        record: record.clone(),
    };
    let (server, client) = tokio::io::duplex(8_192);
    let serving = tokio::spawn(async move {
        let (request, writer) = read_request(server).await?;
        assert_eq!(
            request,
            IpcRequest::DeployStack {
                stack: "web_app".to_owned(),
            }
        );
        let line = serde_json::to_string(&IpcResponse::Deployed { record })?;
        write_line(writer, &line).await?;
        Ok::<_, anyhow::Error>(())
    });

    let request = IpcRequest::DeployStack {
        stack: "web_app".to_owned(),
    };
    let response = hl_ipc::request(client, &request).await?;
    serving.await??;
    assert_eq!(response, expected);
    Ok(())
}

#[tokio::test]
async fn request_maps_failed_response_to_reported_error() -> Result<()> {
    let failure = IpcFailure::MissingCredentials {
        context: "admin.CF_API_TOKEN".to_owned(),
    };
    let response_failure = failure.clone();
    let (server, client) = tokio::io::duplex(8_192);
    let serving = tokio::spawn(async move {
        let (request, writer) = read_request(server).await?;
        assert_eq!(
            request,
            IpcRequest::Rollback {
                stack: "web_app".to_owned(),
                actor: "operator".to_owned(),
            }
        );
        let line = serde_json::to_string(&IpcResponse::Failed {
            error: response_failure,
        })?;
        write_line(writer, &line).await?;
        Ok::<_, anyhow::Error>(())
    });

    let request = IpcRequest::Rollback {
        stack: "web_app".to_owned(),
        actor: "operator".to_owned(),
    };
    let error = match hl_ipc::request(client, &request).await {
        Ok(response) => bail!("expected reported failure, got {response:?}"),
        Err(error) => error,
    };
    serving.await??;
    assert_eq!(error, IpcError::Reported { source: failure });
    Ok(())
}

#[tokio::test]
async fn request_maps_early_eof_to_closed_error() -> Result<()> {
    let (server, client) = tokio::io::duplex(8_192);
    let serving = tokio::spawn(async move {
        let (request, _writer) = read_request(server).await?;
        assert_eq!(request, IpcRequest::Backup);
        Ok::<_, anyhow::Error>(())
    });

    let error = match hl_ipc::request(client, &IpcRequest::Backup).await {
        Ok(response) => bail!("expected closed error, got {response:?}"),
        Err(error) => error,
    };
    serving.await??;
    assert_eq!(error, IpcError::Closed);
    Ok(())
}

#[tokio::test]
async fn request_maps_malformed_json_to_frame_error() -> Result<()> {
    let (server, client) = tokio::io::duplex(8_192);
    let serving = tokio::spawn(async move {
        let (request, writer) = read_request(server).await?;
        assert_eq!(request, IpcRequest::Reconcile);
        write_line(writer, "not valid json").await?;
        Ok::<_, anyhow::Error>(())
    });

    let error = match hl_ipc::request(client, &IpcRequest::Reconcile).await {
        Ok(response) => bail!("expected frame error, got {response:?}"),
        Err(error) => error,
    };
    serving.await??;
    assert_eq!(error, IpcError::Frame);
    Ok(())
}
