//! Shared HTTP transport for Cloudflare API clients.

use std::time::Duration;

use reqwest::Client;

use crate::error::IngressResult;

/// Timeout for establishing a TCP and TLS connection to the Cloudflare API.
pub const CF_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Total timeout for one Cloudflare API request, including the response body.
pub const CF_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Idle lifetime for pooled Cloudflare API connections.
const CF_POOL_IDLE_TIMEOUT: Duration = Duration::from_secs(90);

/// Clonable HTTP transport shared by Cloudflare API clients.
///
/// `reqwest::Client` is internally reference counted, so cloning this wrapper
/// reuses one connection pool instead of creating a new one per operation.
#[derive(Debug, Clone)]
pub struct CloudflareHttpClient {
    pub(super) inner: Client,
}

impl CloudflareHttpClient {
    /// Builds a transport with the default Cloudflare API timeouts.
    pub fn new() -> IngressResult<Self> {
        Self::with_timeouts(CF_CONNECT_TIMEOUT, CF_REQUEST_TIMEOUT)
    }

    /// Builds a transport with explicit connect and request timeouts.
    pub fn with_timeouts(
        connect_timeout: Duration,
        request_timeout: Duration,
    ) -> IngressResult<Self> {
        let inner = Client::builder()
            .connect_timeout(connect_timeout)
            .timeout(request_timeout)
            .pool_idle_timeout(CF_POOL_IDLE_TIMEOUT)
            .build()?;
        Ok(Self { inner })
    }
}
