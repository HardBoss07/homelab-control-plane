//! Access application and policy mutations for the Cloudflare client.

use serde_json::{Value, json};

use super::CloudflareClient;
use crate::cloudflare::{
    ACCESS_SESSION_DURATION, AccessPolicy, CF_PAGE_SIZE, MANAGED_ACCESS_APP_PREFIX,
};
use crate::error::{IngressError, IngressResult};

impl CloudflareClient {
    /// Creates or updates the Access application for a policy and returns its id.
    pub(super) async fn upsert_access_app(&self, policy: &AccessPolicy) -> IngressResult<String> {
        let body = app_body(policy);
        let apps_url = self.endpoint(&format!("/accounts/{}/access/apps", self.account_id));
        let existing = self
            .execute(
                self.http
                    .get(&apps_url)
                    .query(&[("per_page", CF_PAGE_SIZE)]),
            )
            .await?;
        let app_id = existing
            .get("result")
            .and_then(Value::as_array)
            .and_then(|apps| {
                apps.iter()
                    .find(|app| {
                        app.get("domain").and_then(Value::as_str) == Some(policy.domain.as_str())
                    })
                    .or_else(|| {
                        if !policy.name.starts_with(MANAGED_ACCESS_APP_PREFIX) {
                            return None;
                        }
                        apps.iter().find(|app| {
                            app.get("name").and_then(Value::as_str) == Some(policy.name.as_str())
                        })
                    })
                    .and_then(|app| app.get("id"))
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
            });
        match app_id {
            Some(id) => {
                let url = self.endpoint(&format!("/accounts/{}/access/apps/{id}", self.account_id));
                self.execute(self.http.put(url).json(&body)).await?;
                Ok(id)
            }
            None => {
                let value = self.execute(self.http.post(apps_url).json(&body)).await?;
                value
                    .get("result")
                    .and_then(|result| result.get("id"))
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned)
                    .ok_or_else(|| {
                        IngressError::Provider("Access app create response has no id".into())
                    })
            }
        }
    }

    /// Replaces every policy on an application with the single desired policy.
    ///
    /// Deleting first guarantees that identities dropped from `access_emails`
    /// are revoked, and a failure leaves the app closed rather than too open.
    ///
    /// A closed policy (an allow policy with no emails) only clears the
    /// application's policies: with no policies attached Cloudflare denies all
    /// requests to the domain until identities are configured.
    pub(super) async fn replace_access_policies(
        &self,
        app_id: &str,
        policy: &AccessPolicy,
    ) -> IngressResult<()> {
        self.clear_access_policies(app_id).await?;
        if policy.is_closed() {
            return Ok(());
        }
        let url = self.endpoint(&format!(
            "/accounts/{}/access/apps/{app_id}/policies",
            self.account_id
        ));
        self.execute(self.http.post(&url).json(&policy_body(policy)))
            .await?;
        Ok(())
    }

    /// Removes every policy from an application without adding a replacement.
    ///
    /// Used to fail an application closed: with no policies Cloudflare denies
    /// all requests to its domain until identities are configured.
    pub(super) async fn clear_access_policies(&self, app_id: &str) -> IngressResult<()> {
        let url = self.endpoint(&format!(
            "/accounts/{}/access/apps/{app_id}/policies",
            self.account_id
        ));
        let existing = self
            .execute(self.http.get(&url).query(&[("per_page", CF_PAGE_SIZE)]))
            .await?;
        if let Some(policies) = existing.get("result").and_then(Value::as_array) {
            for stale in policies {
                if let Some(id) = stale.get("id").and_then(Value::as_str) {
                    let delete = format!("{url}/{id}");
                    self.execute(self.http.delete(delete)).await?;
                }
            }
        }
        Ok(())
    }
}

fn app_body(policy: &AccessPolicy) -> Value {
    json!({
        "name": policy.name,
        "domain": policy.domain,
        "type": "self_hosted",
        "session_duration": ACCESS_SESSION_DURATION,
    })
}

fn policy_body(policy: &AccessPolicy) -> Value {
    json!({
        "name": policy.name,
        "decision": policy.decision,
        "include": include_rules(policy),
    })
}

fn include_rules(policy: &AccessPolicy) -> Vec<Value> {
    if policy.decision == "bypass" {
        vec![json!({ "everyone": {} })]
    } else {
        // Closed policies never reach here: replace_access_policies clears
        // them without building a policy body.
        policy
            .allowed_emails
            .iter()
            .map(|email| json!({ "email": { "email": email } }))
            .collect()
    }
}
