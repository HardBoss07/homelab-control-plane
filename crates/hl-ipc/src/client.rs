//! Synchronous control client and stream helpers for the local IPC protocol.

use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

use crate::error::IpcError;
use crate::state::{DaemonState, DeploymentRecord, ReconcileSummary, UpdateOutcome};
use crate::wire::{IpcRequest, IpcResponse};

/// One request/response exchange with the control daemon.
pub trait ControlSink: Send + Sync + std::fmt::Debug {
    /// Sends one request and returns the matching daemon response.
    fn exchange(&self, request: &IpcRequest) -> Result<IpcResponse, IpcError>;
}

/// Blocking sink that talks to the daemon socket.
#[derive(Debug, Clone)]
pub struct SocketSink {
    endpoint: std::path::PathBuf,
}

impl SocketSink {
    /// Reads the daemon socket path from the environment.
    #[must_use]
    pub fn from_env() -> Self {
        let path = std::env::var("HOMELAB_D_SOCKET")
            .unwrap_or_else(|_| crate::wire::DEFAULT_SOCKET_PATH.to_owned());
        Self {
            endpoint: path.into(),
        }
    }

    /// Connects to an explicit Unix socket path.
    #[must_use]
    pub fn unix(path: impl Into<std::path::PathBuf>) -> Self {
        Self {
            endpoint: path.into(),
        }
    }
}

impl ControlSink for SocketSink {
    fn exchange(&self, message: &IpcRequest) -> Result<IpcResponse, IpcError> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| IpcError::Runtime)?;
        runtime.block_on(async {
            let stream = connect_unix(&self.endpoint).await?;
            request(stream, message).await
        })
    }
}

/// Sends one request and reads one response from a connected stream.
pub async fn request<S>(stream: S, message: &IpcRequest) -> Result<IpcResponse, IpcError>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    let (reader, mut writer) = tokio::io::split(stream);
    let mut encoded = serde_json::to_string(message).map_err(|_| IpcError::Frame)?;
    encoded.push('\n');
    writer
        .write_all(encoded.as_bytes())
        .await
        .map_err(|_| IpcError::Stream)?;
    writer.flush().await.map_err(|_| IpcError::Stream)?;

    let mut lines = BufReader::new(reader).lines();
    match lines.next_line().await.map_err(|_| IpcError::Stream)? {
        Some(line) => decode_response(&line),
        None => Err(IpcError::Closed),
    }
}

fn decode_response(line: &str) -> Result<IpcResponse, IpcError> {
    let response: IpcResponse = serde_json::from_str(line).map_err(|_| IpcError::Frame)?;
    normalize_response(response)
}

fn normalize_response(response: IpcResponse) -> Result<IpcResponse, IpcError> {
    match response {
        IpcResponse::Failed { error } => Err(IpcError::Reported { source: error }),
        other => Ok(other),
    }
}

/// Connects to the daemon's Unix socket.
pub async fn connect_unix(
    path: impl AsRef<std::path::Path>,
) -> Result<tokio::net::UnixStream, IpcError> {
    tokio::net::UnixStream::connect(path)
        .await
        .map_err(|_| IpcError::Connect)
}

/// Typed client for the control daemon IPC commands.
#[derive(Debug, Clone)]
pub struct ControlClient {
    sink: Arc<dyn ControlSink>,
}

impl ControlClient {
    /// Wraps an injectable transport sink.
    #[must_use]
    pub fn new(sink: Arc<dyn ControlSink>) -> Self {
        Self { sink }
    }

    /// Builds a client that connects using the daemon environment.
    #[must_use]
    pub fn from_env() -> Self {
        Self::new(Arc::new(SocketSink::from_env()))
    }

    /// Sends one raw wire request through the sink and normalizes reported failures.
    pub fn exchange(&self, message: &IpcRequest) -> Result<IpcResponse, IpcError> {
        normalize_response(self.sink.exchange(message)?)
    }

    /// Fetches the current daemon state snapshot.
    pub fn status(&self) -> Result<DaemonState, IpcError> {
        match self.exchange(&IpcRequest::Status)? {
            IpcResponse::Status { state } => Ok(state),
            other => Err(unexpected(&other)),
        }
    }

    /// Deploys one stack using its pinned configuration.
    pub fn deploy(&self, stack: &str) -> Result<DeploymentRecord, IpcError> {
        match self.exchange(&IpcRequest::DeployStack {
            stack: stack.to_owned(),
        })? {
            IpcResponse::Deployed { record } => Ok(record),
            other => Err(unexpected(&other)),
        }
    }

    /// Runs one ingress reconciliation pass.
    pub fn reconcile(&self) -> Result<ReconcileSummary, IpcError> {
        match self.exchange(&IpcRequest::Reconcile)? {
            IpcResponse::Reconcile { summary } => Ok(summary),
            other => Err(unexpected(&other)),
        }
    }

    /// Updates one stack to its newest pinned digest.
    pub fn update(&self, stack: &str) -> Result<UpdateOutcome, IpcError> {
        match self.exchange(&IpcRequest::UpdateStack {
            stack: stack.to_owned(),
        })? {
            IpcResponse::Updated { outcome } => Ok(outcome),
            other => Err(unexpected(&other)),
        }
    }

    /// Rolls one stack back to its recorded deployment digest.
    pub fn rollback(&self, stack: &str, actor: &str) -> Result<DeploymentRecord, IpcError> {
        match self.exchange(&IpcRequest::Rollback {
            stack: stack.to_owned(),
            actor: actor.to_owned(),
        })? {
            IpcResponse::RolledBack { record } => Ok(record),
            other => Err(unexpected(&other)),
        }
    }

    /// Triggers one Restic backup pass and returns the daemon detail.
    pub fn backup(&self) -> Result<String, IpcError> {
        match self.exchange(&IpcRequest::Backup)? {
            IpcResponse::Backup { detail } => Ok(detail),
            other => Err(unexpected(&other)),
        }
    }
}

fn unexpected(response: &IpcResponse) -> IpcError {
    IpcError::Unexpected(format!("{response:?}"))
}
