//! Cloudflare Under Attack Mode detection and scoped Configuration Rule exemption.

use std::collections::BTreeSet;

use reqwest::StatusCode;
use serde_json::{Value, json};

use super::client::{CloudflareClient, check_success};
use super::config_rules_types::{
    CONFIG_SETTINGS_PHASE, ConfigurationRule, RuleOutcome, SecurityLevelParameters,
    UAM_BYPASS_RULE_REF,
};
use crate::error::{IngressError, IngressResult};

impl CloudflareClient {
    /// Reads the zone security level setting.
    pub async fn get_security_level(&self, zone_id: &str) -> IngressResult<String> {
        let url = self.endpoint(&format!("/zones/{zone_id}/settings/security_level"));
        let (status, value) = self.send(self.http.get(url)).await?;
        check_success(status, &value)?;
        parse_security_level(&value)
    }

    /// Creates or updates the managed Under Attack exemption rule for `hosts`.
    ///
    /// Returns `NotUnderAttack` without touching rulesets when the zone is not
    /// in Under Attack mode. A missing Config Rules permission returns
    /// `MissingPermissions` instead of failing the caller.
    pub async fn ensure_under_attack_exception(
        &self,
        zone_id: &str,
        hosts: &[String],
    ) -> IngressResult<RuleOutcome> {
        let (status, value) = self
            .send(
                self.http
                    .get(self.endpoint(&format!("/zones/{zone_id}/settings/security_level"))),
            )
            .await?;
        if status == StatusCode::FORBIDDEN {
            return Ok(RuleOutcome::MissingPermissions);
        }
        check_success(status, &value)?;
        if parse_security_level(&value)? != "under_attack" {
            return Ok(RuleOutcome::NotUnderAttack);
        }

        let hosts = normalized_hosts(hosts);
        if hosts.is_empty() {
            return Ok(RuleOutcome::NotUnderAttack);
        }
        let desired = desired_rule(&under_attack_host_expression(&hosts));
        let desired_value = serde_json::to_value(&desired)?;

        let entrypoint = self.endpoint(&format!(
            "/zones/{zone_id}/rulesets/phases/{CONFIG_SETTINGS_PHASE}/entrypoint"
        ));
        let (status, value) = self.send(self.http.get(entrypoint)).await?;
        if status == StatusCode::FORBIDDEN {
            return Ok(RuleOutcome::MissingPermissions);
        }
        if status == StatusCode::NOT_FOUND {
            return self.create_entrypoint_ruleset(zone_id, &desired).await;
        }
        check_success(status, &value)?;

        let ruleset = value.get("result").ok_or_else(|| {
            IngressError::Provider("config ruleset response has no result".into())
        })?;
        let ruleset_id = ruleset
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| IngressError::Provider("config ruleset response has no id".into()))?;
        upsert_rule(self, zone_id, ruleset_id, ruleset, &desired, &desired_value).await
    }

    async fn create_entrypoint_ruleset(
        &self,
        zone_id: &str,
        rule: &ConfigurationRule,
    ) -> IngressResult<RuleOutcome> {
        let url = self.endpoint(&format!("/zones/{zone_id}/rulesets"));
        let body = json!({
            "name": "homelab-control-plane configuration rules",
            "kind": "zone",
            "phase": CONFIG_SETTINGS_PHASE,
            "rules": [rule],
        });
        let (status, value) = self.send(self.http.post(url).json(&body)).await?;
        if status == StatusCode::FORBIDDEN {
            return Ok(RuleOutcome::MissingPermissions);
        }
        check_success(status, &value)?;
        Ok(RuleOutcome::Created)
    }
}

async fn upsert_rule(
    client: &CloudflareClient,
    zone_id: &str,
    ruleset_id: &str,
    ruleset: &Value,
    desired: &ConfigurationRule,
    desired_value: &Value,
) -> IngressResult<RuleOutcome> {
    let rules = ruleset
        .get("rules")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let existing = rules
        .iter()
        .find(|rule| rule.get("ref").and_then(Value::as_str) == Some(UAM_BYPASS_RULE_REF));
    match existing {
        Some(rule) if rule_matches(rule, desired_value) => Ok(RuleOutcome::Unchanged),
        Some(rule) => {
            let rule_id = rule
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| IngressError::Provider("managed config rule has no id".into()))?;
            let url = client.endpoint(&format!(
                "/zones/{zone_id}/rulesets/{ruleset_id}/rules/{rule_id}"
            ));
            let (status, value) = client.send(client.http.patch(url).json(desired)).await?;
            if status == StatusCode::FORBIDDEN {
                return Ok(RuleOutcome::MissingPermissions);
            }
            check_success(status, &value)?;
            Ok(RuleOutcome::Updated)
        }
        None => {
            let url = client.endpoint(&format!("/zones/{zone_id}/rulesets/{ruleset_id}/rules"));
            let (status, value) = client.send(client.http.post(url).json(desired)).await?;
            if status == StatusCode::FORBIDDEN {
                return Ok(RuleOutcome::MissingPermissions);
            }
            check_success(status, &value)?;
            Ok(RuleOutcome::Created)
        }
    }
}

fn parse_security_level(value: &Value) -> IngressResult<String> {
    value
        .get("result")
        .and_then(|result| result.get("value"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| IngressError::Provider("security level response has no result.value".into()))
}

/// Formats the Cloudflare host expression for the normalized exempt hosts.
///
/// Returns an empty string when the normalized slice is empty, instead of an
/// invalid Cloudflare expression such as `(http.host in {})`.
#[must_use]
pub fn under_attack_host_expression(hosts: &[String]) -> String {
    let hosts = normalized_hosts(hosts);
    if hosts.is_empty() {
        return String::new();
    }
    if hosts.len() == 1 {
        return format!("(http.host eq \"{}\")", escape_host(&hosts[0]));
    }
    let quoted = hosts
        .iter()
        .map(|host| format!("\"{}\"", escape_host(host)))
        .collect::<Vec<_>>()
        .join(" ");
    format!("(http.host in {{{quoted}}})")
}

fn normalized_hosts(hosts: &[String]) -> Vec<String> {
    hosts
        .iter()
        .map(|host| host.trim().to_ascii_lowercase())
        .filter(|host| !host.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn escape_host(host: &str) -> String {
    host.replace('\\', "\\\\").replace('"', "\\\"")
}

fn desired_rule(expression: &str) -> ConfigurationRule {
    ConfigurationRule {
        reference: UAM_BYPASS_RULE_REF.to_owned(),
        description:
            "homelab-control-plane: exempt admin console and webhooks from Under Attack mode"
                .to_owned(),
        expression: expression.to_owned(),
        action: "set_config".to_owned(),
        action_parameters: SecurityLevelParameters {
            security_level: "essentially_off".to_owned(),
        },
        enabled: true,
    }
}

fn rule_matches(existing: &Value, desired: &Value) -> bool {
    [
        "ref",
        "description",
        "expression",
        "action",
        "action_parameters",
        "enabled",
    ]
    .iter()
    .all(|key| existing.get(*key) == desired.get(*key))
}
