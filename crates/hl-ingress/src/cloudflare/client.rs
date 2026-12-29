use std::fmt;

use async_trait::async_trait;
use reqwest::{Client, RequestBuilder, StatusCode};
use serde_json::Value;
use zeroize::Zeroizing;

use crate::cloudflare::{
    AccessApplication, AccessPolicy, CF_PAGE_SIZE, CLOUDFLARE_API_BASE, DnsRecord, IngressProvider,
    TunnelConfiguration,
};
use crate::error::{IngressError, IngressResult};

mod access;
mod http;
mod tunnel;

pub use http::CloudflareHttpClient;
pub use tunnel::credentials_from_connector_token;

/// Newly created Cloudflare Tunnel with its standard credentials document.
pub struct CreatedTunnel {
    pub id: String,
    pub name: String,
    pub credentials_json: Zeroizing<String>,
}

impl fmt::Debug for CreatedTunnel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CreatedTunnel")
            .field("id", &self.id)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// Cloudflare REST API client authenticated with a scoped API token.
#[derive(Clone)]
pub struct CloudflareClient {
    pub(super) http: Client,
    api_token: Zeroizing<String>,
    account_id: String,
    zone_id: String,
    base_url: String,
}

impl CloudflareClient {
    /// Builds a client for the public Cloudflare API with bounded timeouts.
    pub fn new(
        api_token: impl Into<String>,
        account_id: impl Into<String>,
        zone_id: impl Into<String>,
    ) -> IngressResult<Self> {
        Ok(Self::with_http_client(
            CloudflareHttpClient::new()?,
            api_token,
            account_id,
            zone_id,
        ))
    }

    /// Builds a client around a shared pooled HTTP transport.
    #[must_use]
    pub fn with_http_client(
        http: CloudflareHttpClient,
        api_token: impl Into<String>,
        account_id: impl Into<String>,
        zone_id: impl Into<String>,
    ) -> Self {
        Self {
            http: http.inner,
            api_token: Zeroizing::new(api_token.into()),
            account_id: account_id.into(),
            zone_id: zone_id.into(),
            base_url: CLOUDFLARE_API_BASE.to_owned(),
        }
    }

    /// Overrides the API base URL. Intended for local test servers.
    #[must_use]
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into();
        self
    }

    /// Confirms the token can read the configured zone. Used before storing
    /// onboarding credentials so an invalid token fails immediately.
    pub async fn verify_zone(&self) -> IngressResult<()> {
        let url = self.endpoint(&format!("/zones/{}", self.zone_id));
        self.execute(self.http.get(url)).await?;
        Ok(())
    }

    pub(super) fn endpoint(&self, suffix: &str) -> String {
        format!("{}{}", self.base_url.trim_end_matches('/'), suffix)
    }

    pub(super) async fn send(&self, request: RequestBuilder) -> IngressResult<(StatusCode, Value)> {
        let response = request.bearer_auth(self.api_token.as_str()).send().await?;
        let status = response.status();
        let value: Value = response.json().await?;
        Ok((status, value))
    }

    pub(super) async fn execute(&self, request: RequestBuilder) -> IngressResult<Value> {
        let (status, value) = self.send(request).await?;
        check_success(status, &value)?;
        Ok(value)
    }
}

impl fmt::Debug for CloudflareClient {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CloudflareClient")
            .field("account_id", &self.account_id)
            .field("zone_id", &self.zone_id)
            .finish_non_exhaustive()
    }
}

#[async_trait]
impl IngressProvider for CloudflareClient {
    async fn put_tunnel_config(
        &self,
        tunnel_id: &str,
        config: &TunnelConfiguration,
    ) -> IngressResult<()> {
        let url = self.endpoint(&format!(
            "/accounts/{}/cfd_tunnel/{tunnel_id}/configurations",
            self.account_id
        ));
        self.execute(self.http.put(url).json(config)).await?;
        Ok(())
    }

    async fn get_tunnel_config(
        &self,
        tunnel_id: &str,
    ) -> IngressResult<Option<TunnelConfiguration>> {
        let url = self.endpoint(&format!(
            "/accounts/{}/cfd_tunnel/{tunnel_id}/configurations",
            self.account_id
        ));
        let value = self.execute(self.http.get(url)).await?;
        let config = value
            .get("result")
            .and_then(|result| result.get("config"))
            .cloned();
        match config {
            Some(config) if !config.is_null() => Ok(Some(TunnelConfiguration {
                config: serde_json::from_value(config)?,
            })),
            _ => Ok(None),
        }
    }

    async fn list_dns_records(&self) -> IngressResult<Vec<DnsRecord>> {
        let url = self.endpoint(&format!("/zones/{}/dns_records", self.zone_id));
        // Query every record type so existing A/AAAA records on a managed
        // hostname are updated to the tunnel CNAME instead of colliding.
        let value = self
            .execute(self.http.get(url).query(&[("per_page", CF_PAGE_SIZE)]))
            .await?;
        let result = value
            .get("result")
            .cloned()
            .ok_or_else(|| IngressError::Provider("DNS list response has no result".into()))?;
        Ok(serde_json::from_value(result)?)
    }

    async fn create_dns_record(&self, record: &DnsRecord) -> IngressResult<()> {
        let url = self.endpoint(&format!("/zones/{}/dns_records", self.zone_id));
        self.execute(self.http.post(url).json(record)).await?;
        Ok(())
    }

    async fn update_dns_record(&self, id: &str, record: &DnsRecord) -> IngressResult<()> {
        let url = self.endpoint(&format!("/zones/{}/dns_records/{id}", self.zone_id));
        self.execute(self.http.patch(url).json(record)).await?;
        Ok(())
    }

    async fn delete_dns_record(&self, id: &str) -> IngressResult<()> {
        let url = self.endpoint(&format!("/zones/{}/dns_records/{id}", self.zone_id));
        self.execute(self.http.delete(url)).await?;
        Ok(())
    }

    async fn put_access_policy(&self, policy: &AccessPolicy) -> IngressResult<()> {
        let app_id = self.upsert_access_app(policy).await?;
        self.replace_access_policies(&app_id, policy).await
    }

    async fn list_access_applications(&self) -> IngressResult<Vec<AccessApplication>> {
        let url = self.endpoint(&format!("/accounts/{}/access/apps", self.account_id));
        let value = self
            .execute(self.http.get(url).query(&[("per_page", CF_PAGE_SIZE)]))
            .await?;
        let result = value
            .get("result")
            .cloned()
            .ok_or_else(|| IngressError::Provider("Access list response has no result".into()))?;
        Ok(serde_json::from_value(result)?)
    }

    async fn delete_access_application(&self, id: &str) -> IngressResult<()> {
        let url = self.endpoint(&format!("/accounts/{}/access/apps/{id}", self.account_id));
        self.execute(self.http.delete(url)).await?;
        Ok(())
    }
}

pub(super) fn check_success(status: StatusCode, value: &Value) -> IngressResult<()> {
    let success = value.get("success").and_then(Value::as_bool);
    if !status.is_success() || success == Some(false) {
        return Err(IngressError::Provider(error_message(value)));
    }
    Ok(())
}

pub(super) fn error_message(value: &Value) -> String {
    let messages = value
        .get("errors")
        .and_then(Value::as_array)
        .map(|errors| {
            errors
                .iter()
                .filter_map(|error| {
                    error
                        .get("message")
                        .and_then(Value::as_str)
                        .map(ToOwned::to_owned)
                })
                .collect::<Vec<_>>()
                .join("; ")
        })
        .filter(|message| !message.is_empty());
    messages.unwrap_or_else(|| "Cloudflare API returned an unsuccessful response".into())
}
