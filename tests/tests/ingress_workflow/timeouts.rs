//! Bounded Cloudflare HTTP timeouts and pooled connection reuse.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use hl_ingress::{CloudflareClient, CloudflareHttpClient, IngressError, IngressProvider};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn stalled_server_times_out_within_the_configured_window() -> Result<()> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let server = tokio::spawn(async move {
        if let Ok((socket, _)) = listener.accept().await {
            tokio::time::sleep(Duration::from_secs(5)).await;
            drop(socket);
        }
    });

    let http = CloudflareHttpClient::with_timeouts(
        Duration::from_millis(100),
        Duration::from_millis(300),
    )?;
    let client = CloudflareClient::with_http_client(http, "token", "account", "zone")
        .with_base_url(format!("http://{address}"));

    let started = Instant::now();
    let error = client
        .verify_zone()
        .await
        .expect_err("stalled request must time out");
    let elapsed = started.elapsed();
    assert!(
        elapsed < Duration::from_secs(1),
        "timeout took {elapsed:?}, expected under one second"
    );
    match error {
        IngressError::Http(source) => {
            assert!(source.is_timeout(), "expected timeout, got {source}");
        }
        other => bail!("expected an HTTP timeout error, got {other:?}"),
    }
    server.abort();
    Ok(())
}

async fn serve_json_connection(mut socket: tokio::net::TcpStream) -> Result<()> {
    let body = br#"{"success":true,"result":[]}"#;
    let response = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: keep-alive\r\n\r\n",
        body.len()
    );
    let mut buffer = [0u8; 1024];
    loop {
        let mut request = Vec::new();
        loop {
            let read = socket.read(&mut buffer).await?;
            if read == 0 {
                return Ok(());
            }
            request.extend_from_slice(&buffer[..read]);
            if request.windows(4).any(|window| window == b"\r\n\r\n") {
                break;
            }
        }
        socket.write_all(response.as_bytes()).await?;
        socket.write_all(body).await?;
        socket.flush().await?;
    }
}

#[tokio::test]
async fn sequential_requests_reuse_one_tcp_connection() -> Result<()> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let accepted = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&accepted);
    let server = tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                break;
            };
            counter.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let _ = serve_json_connection(socket).await;
            });
        }
    });

    let http = CloudflareHttpClient::with_timeouts(Duration::from_secs(1), Duration::from_secs(2))?;
    let client = CloudflareClient::with_http_client(http, "token", "account", "zone")
        .with_base_url(format!("http://{address}"));

    assert!(client.list_dns_records().await?.is_empty());
    assert!(client.list_dns_records().await?.is_empty());
    assert_eq!(
        accepted.load(Ordering::SeqCst),
        1,
        "the pooled client must reuse the accepted TCP connection"
    );
    server.abort();
    Ok(())
}
