use std::fmt;

use async_trait::async_trait;
use reqwest::{Client, RequestBuilder};
use serde_json::{Value, json};
use zeroize::Zeroizing;

use crate::cloudflare::{
    AccessPolicy, CLOUDFLARE_API_BASE, DnsRecord, IngressProvider, TunnelConfiguration,
};
use crate::error::{IngressError, IngressResult};

/// Cloudflare REST API client authenticated with a scoped API token.
pub struct CloudflareClient {
    http: Client,
    api_token: Zeroizing<String>,
    account_id: String,
    zone_id: String,
    base_url: String,
}

impl CloudflareClient {
    /// Builds a client for the public Cloudflare API.
    #[must_use]
    pub fn new(
        api_token: impl Into<String>,
        account_id: impl Into<String>,
        zone_id: impl Into<String>,
    ) -> Self {
        Self {
            http: Client::new(),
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

    fn endpoint(&self, suffix: &str) -> String {
        format!("{}{}", self.base_url.trim_end_matches('/'), suffix)
    }

    async fn execute(&self, request: RequestBuilder) -> IngressResult<Value> {
        let response = request.bearer_auth(self.api_token.as_str()).send().await?;
        let status = response.status();
        let value: Value = response.json().await?;
        let success = value.get("success").and_then(Value::as_bool);
        if !status.is_success() || success == Some(false) {
            return Err(IngressError::Provider(error_message(&value)));
        }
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
            Some(config) if !config.is_null() => Ok(Some(serde_json::from_value(config)?)),
            _ => Ok(None),
        }
    }

    async fn list_dns_records(&self) -> IngressResult<Vec<DnsRecord>> {
        let url = self.endpoint(&format!("/zones/{}/dns_records", self.zone_id));
        let value = self
            .execute(
                self.http
                    .get(url)
                    .query(&[("type", "CNAME"), ("per_page", "100")]),
            )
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
        let include: Vec<Value> = if policy.allowed_emails.is_empty() {
            vec![json!({ "email_domain": { "domain": policy.allowed_domain } })]
        } else {
            policy
                .allowed_emails
                .iter()
                .map(|email| json!({ "email": { "email": email } }))
                .collect()
        };
        let body = json!({
            "name": policy.name,
            "domain": policy.domain,
            "type": "self_hosted",
            "session_duration": "24h",
            "policies": [{
                "name": policy.name,
                "decision": policy.decision,
                "include": include,
            }],
        });
        let apps_url = self.endpoint(&format!("/accounts/{}/access/apps", self.account_id));
        let existing = self
            .execute(self.http.get(&apps_url).query(&[("per_page", "100")]))
            .await?;
        let app_id = existing
            .get("result")
            .and_then(Value::as_array)
            .and_then(|apps| {
                apps.iter()
                    .find(|app| {
                        app.get("domain").and_then(Value::as_str) == Some(policy.domain.as_str())
                    })
                    .and_then(|app| app.get("id"))
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            });
        match app_id {
            Some(id) => {
                let url = self.endpoint(&format!("/accounts/{}/access/apps/{id}", self.account_id));
                self.execute(self.http.put(url).json(&body)).await?;
            }
            None => {
                self.execute(self.http.post(apps_url).json(&body)).await?;
            }
        }
        Ok(())
    }
}

fn error_message(value: &Value) -> String {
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
