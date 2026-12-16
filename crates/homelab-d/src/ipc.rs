//! Local IPC server transport and platform listeners for the daemon.

mod handler;

use std::sync::Arc;

use hl_ipc::IpcFailure;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

#[cfg(unix)]
pub use hl_ipc::connect_unix;
pub use hl_ipc::{
    DEFAULT_IPC_ADDR, DEFAULT_SOCKET_PATH, IPC_SOCKET_MODE, IpcRequest, IpcResponse, WIRE_VERSION,
    connect_tcp, request,
};

use crate::context::DaemonContext;
use crate::error::{DaemonError, DaemonResult};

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
            Ok(request) => handler::handle_request(&context, request).await,
            Err(error) => IpcResponse::Failed {
                error: IpcFailure::Protocol {
                    detail: error.to_string(),
                },
            },
        };

        let mut encoded = serde_json::to_string(&response)?;
        encoded.push('\n');
        writer.write_all(encoded.as_bytes()).await.map_err(ipc_io)?;
        writer.flush().await.map_err(ipc_io)?;
    }

    Ok(())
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
