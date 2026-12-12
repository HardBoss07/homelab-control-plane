//! Local IPC protocol, in-process stream server, and platform transports.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

use crate::context::DaemonContext;
use crate::error::{DaemonError, DaemonResult};
use crate::scheduler::{ReconcileSummary, reconcile_pass};
use crate::state::DaemonState;

/// Default Unix domain socket path used by systemd deployments.
pub const DEFAULT_SOCKET_PATH: &str = "/run/homelab-d/homelab-d.sock";
/// Default loopback TCP IPC endpoint used on non-Unix hosts.
pub const DEFAULT_IPC_ADDR: &str = "127.0.0.1:8788";
/// POSIX mode enforced on the Unix IPC socket.
pub const IPC_SOCKET_MODE: u32 = 0o600;

/// Request sent by `hl-cli` or `hl-tui` over the local socket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command", rename_all = "kebab-case")]
pub enum IpcRequest {
    Status,
    Reconcile,
    DeployStack { stack: String },
    Rollback { stack: String, actor: String },
    Backup,
}

/// Response returned by the daemon for one request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "kebab-case")]
pub enum IpcResponse {
    Status {
        state: DaemonState,
    },
    Reconcile {
        summary: ReconcileSummary,
    },
    Deployed {
        record: crate::state::DeploymentRecord,
    },
    RolledBack {
        record: crate::state::DeploymentRecord,
    },
    Backup {
        detail: String,
    },
    Error {
        message: String,
    },
}

/// Continues serving JSON line requests until the peer closes the stream.
pub async fn serve_stream<S>(context: Arc<DaemonContext>, stream: S) -> DaemonResult<()>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    let (reader, mut writer) = tokio::io::split(stream);
    let mut lines = BufReader::new(reader).lines();

    while let Some(line) = lines.next_line().await.map_err(ipc_io)? {
        if line.trim().is_empty() {
            continue;
        }

        let response = match serde_json::from_str::<IpcRequest>(&line) {
            Ok(request) => handle_request(&context, request).await,
            Err(error) => IpcResponse::Error {
                message: error.to_string(),
            },
        };

        let mut encoded = serde_json::to_string(&response)?;
        encoded.push('\n');
        writer.write_all(encoded.as_bytes()).await.map_err(ipc_io)?;
        writer.flush().await.map_err(ipc_io)?;
    }

    Ok(())
}

/// Sends one request and reads one response from a connected stream.
pub async fn request<S>(stream: S, request: &IpcRequest) -> DaemonResult<IpcResponse>
where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    let (reader, mut writer) = tokio::io::split(stream);
    let mut encoded = serde_json::to_string(request)?;
    encoded.push('\n');
    writer.write_all(encoded.as_bytes()).await.map_err(ipc_io)?;
    writer.flush().await.map_err(ipc_io)?;

    let mut lines = BufReader::new(reader).lines();
    match lines.next_line().await.map_err(ipc_io)? {
        Some(line) => Ok(serde_json::from_str(&line)?),
        None => Err(DaemonError::Ipc(
            "peer closed the connection before responding".into(),
        )),
    }
}

async fn handle_request(context: &Arc<DaemonContext>, request: IpcRequest) -> IpcResponse {
    match request {
        IpcRequest::Status => IpcResponse::Status {
            state: context.state_snapshot().await,
        },
        IpcRequest::Reconcile => match reconcile_pass(context).await {
            Ok(summary) => IpcResponse::Reconcile { summary },
            Err(error) => IpcResponse::Error {
                message: error.to_string(),
            },
        },
        IpcRequest::DeployStack { stack } => {
            match context
                .deploy_stack(&stack, crate::state::TriggerSource::Manual)
                .await
            {
                Ok(record) => IpcResponse::Deployed { record },
                Err(error) => IpcResponse::Error {
                    message: error.to_string(),
                },
            }
        }
        IpcRequest::Rollback { stack, actor } => match context.rollback_stack(&stack, &actor).await
        {
            Ok(record) => IpcResponse::RolledBack { record },
            Err(error) => IpcResponse::Error {
                message: error.to_string(),
            },
        },
        IpcRequest::Backup => {
            let credentials = match context.backup_credentials_now().await {
                Ok(Some(credentials)) => credentials,
                Ok(None) => {
                    return IpcResponse::Error {
                        message: "backup credentials are not configured".into(),
                    };
                }
                Err(error) => {
                    return IpcResponse::Error {
                        message: error.to_string(),
                    };
                }
            };
            let (repository, password) = (credentials.repository, credentials.password);
            match crate::scheduler::backup_pass(context, repository, password).await {
                Ok(report) => IpcResponse::Backup {
                    detail: format!(
                        "backup completed for {} hooked stack(s)",
                        report.stacks_hooked.len()
                    ),
                },
                Err(error) => IpcResponse::Error {
                    message: error.to_string(),
                },
            }
        }
    }
}

fn ipc_io(source: std::io::Error) -> DaemonError {
    DaemonError::Ipc(source.to_string())
}

/// Accepts Unix socket connections and serves the IPC protocol concurrently.
#[cfg(unix)]
pub async fn serve_unix(
    context: Arc<DaemonContext>,
    path: impl AsRef<std::path::Path>,
) -> DaemonResult<()> {
    use std::os::unix::fs::PermissionsExt;

    use tokio::net::UnixListener;

    let path = path.as_ref();
    if path.exists() {
        std::fs::remove_file(path).map_err(|source| DaemonError::Io {
            path: path.to_path_buf(),
            source,
        })?;
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).map_err(|source| DaemonError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    let listener = UnixListener::bind(path).map_err(ipc_io)?;
    let permissions = std::fs::Permissions::from_mode(IPC_SOCKET_MODE);
    std::fs::set_permissions(path, permissions).map_err(|source| DaemonError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    tracing::info!(socket = %path.display(), "local IPC listening");
    loop {
        let (stream, _) = listener.accept().await.map_err(ipc_io)?;
        let context = Arc::clone(&context);
        tokio::spawn(async move {
            if let Err(error) = serve_stream(context, stream).await {
                tracing::warn!(%error, "IPC connection failed");
            }
        });
    }
}

/// Connects to the daemon's Unix socket.
#[cfg(unix)]
pub async fn connect_unix(
    path: impl AsRef<std::path::Path>,
) -> DaemonResult<tokio::net::UnixStream> {
    tokio::net::UnixStream::connect(path).await.map_err(ipc_io)
}

/// Accepts TCP loopback connections for platforms without Unix sockets.
pub async fn serve_tcp(
    context: Arc<DaemonContext>,
    address: std::net::SocketAddr,
) -> DaemonResult<()> {
    use tokio::net::TcpListener;

    if !address.ip().is_loopback() {
        return Err(DaemonError::Ipc(format!(
            "refusing to bind unauthenticated IPC to non-loopback address {address}"
        )));
    }
    let listener = TcpListener::bind(address).await.map_err(ipc_io)?;
    tracing::info!(%address, "local IPC listening");
    loop {
        let (stream, _) = listener.accept().await.map_err(ipc_io)?;
        let context = Arc::clone(&context);
        tokio::spawn(async move {
            if let Err(error) = serve_stream(context, stream).await {
                tracing::warn!(%error, "IPC connection failed");
            }
        });
    }
}

/// Connects to a loopback TCP IPC endpoint.
pub async fn connect_tcp(address: std::net::SocketAddr) -> DaemonResult<tokio::net::TcpStream> {
    tokio::net::TcpStream::connect(address)
        .await
        .map_err(ipc_io)
}
