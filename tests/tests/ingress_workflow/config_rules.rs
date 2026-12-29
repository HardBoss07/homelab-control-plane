//! Cloudflare Under Attack Mode exemption rule behavior.

use std::sync::Arc;

use crate::config_rules_support::{MockState, bodies, calls, spawn};
use anyhow::Result;
use hl_ingress::{RuleOutcome, UAM_BYPASS_RULE_REF, under_attack_host_expression};
use serde_json::{Value, json};

fn managed_rule(expression: &str) -> Value {
    json!({
        "id": "managed-1",
        "ref": UAM_BYPASS_RULE_REF,
        "description": "homelab-control-plane: exempt admin console and webhooks from Under Attack mode",
        "expression": expression,
        "action": "set_config",
        "action_parameters": { "security_level": "essentially_off" },
        "enabled": true
    })
}

#[tokio::test]
async fn security_level_not_under_attack_is_a_no_op() -> Result<()> {
    let state = Arc::new(MockState::new("medium"));
    let (client, server) = spawn(Arc::clone(&state)).await?;
    assert_eq!(client.get_security_level("zone").await?, "medium");
    let outcome = client
        .ensure_under_attack_exception("zone", &["control.example.com".to_owned()])
        .await?;
    assert_eq!(outcome, RuleOutcome::NotUnderAttack);
    let recorded = calls(&state)?;
    assert!(
        recorded
            .iter()
            .all(|call| call.ends_with("/settings/security_level")),
        "rulesets must not be touched when not under attack: {recorded:?}"
    );
    server.abort();
    Ok(())
}

#[tokio::test]
async fn missing_ruleset_is_created_with_the_bypass_rule() -> Result<()> {
    let state = Arc::new(MockState::new("under_attack"));
    let (client, server) = spawn(Arc::clone(&state)).await?;
    let outcome = client
        .ensure_under_attack_exception("zone", &["control.example.com".to_owned()])
        .await?;
    assert_eq!(outcome, RuleOutcome::Created);

    let payloads = bodies(&state)?;
    assert_eq!(payloads.len(), 1);
    assert!(
        payloads[0]["name"]
            .as_str()
            .is_some_and(|name| !name.trim().is_empty()),
        "ruleset creation must include a non-empty name: {}",
        payloads[0]
    );
    assert_eq!(payloads[0]["kind"], "zone");
    assert_eq!(payloads[0]["phase"], "http_config_settings");
    let rule = &payloads[0]["rules"][0];
    assert_eq!(rule["ref"], UAM_BYPASS_RULE_REF);
    assert_eq!(rule["action"], "set_config");
    assert_eq!(
        rule["action_parameters"]["security_level"],
        "essentially_off"
    );
    assert_eq!(rule["enabled"], true);
    assert_eq!(rule["expression"], "(http.host eq \"control.example.com\")");
    let recorded = calls(&state)?;
    assert!(
        recorded
            .iter()
            .any(|call| call.starts_with("POST ") && call.ends_with("/rulesets"))
    );
    server.abort();
    Ok(())
}

#[tokio::test]
async fn existing_ruleset_preserves_unrelated_rules_and_upserts_managed_rule() -> Result<()> {
    let mut mock = MockState::new("under_attack");
    mock.ruleset = Some(json!({
        "id": "rs-1",
        "kind": "zone",
        "phase": "http_config_settings",
        "rules": [{
            "id": "other-1",
            "ref": "customer_rule",
            "expression": "(http.host eq \"other.example.com\")",
            "action": "set_config",
            "enabled": true
        }]
    }));
    let state = Arc::new(mock);
    let (client, server) = spawn(Arc::clone(&state)).await?;
    let outcome = client
        .ensure_under_attack_exception("zone", &["control.example.com".to_owned()])
        .await?;
    assert_eq!(outcome, RuleOutcome::Created);

    let recorded = calls(&state)?;
    assert!(
        recorded
            .iter()
            .any(|call| call == "POST /zones/zone/rulesets/rs-1/rules"),
        "unexpected calls: {recorded:?}"
    );
    assert!(!recorded.iter().any(|call| call.starts_with("PUT ")));
    let payloads = bodies(&state)?;
    assert_eq!(payloads.len(), 1);
    assert_eq!(payloads[0]["ref"], UAM_BYPASS_RULE_REF);
    assert_eq!(
        payloads[0]["expression"],
        "(http.host eq \"control.example.com\")"
    );
    server.abort();
    Ok(())
}

#[tokio::test]
async fn existing_managed_rule_is_patched_without_duplication() -> Result<()> {
    let mut state = MockState::new("under_attack");
    state.ruleset = Some(json!({
        "id": "rs-1",
        "rules": [
            {
                "id": "other-1",
                "ref": "customer_rule",
                "expression": "(http.host eq \"other.example.com\")",
                "action": "set_config",
                "enabled": true
            },
            managed_rule("(http.host eq \"old.example.com\")")
        ]
    }));
    let state = Arc::new(state);
    let (client, server) = spawn(Arc::clone(&state)).await?;
    let outcome = client
        .ensure_under_attack_exception("zone", &["control.example.com".to_owned()])
        .await?;
    assert_eq!(outcome, RuleOutcome::Updated);
    let recorded = calls(&state)?;
    assert!(
        recorded
            .iter()
            .any(|call| call == "PATCH /zones/zone/rulesets/rs-1/rules/managed-1"),
        "unexpected calls: {recorded:?}"
    );
    assert!(
        !recorded
            .iter()
            .any(|call| call == "POST /zones/zone/rulesets/rs-1/rules"),
        "managed rule must be updated, not duplicated: {recorded:?}"
    );
    let payloads = bodies(&state)?;
    assert_eq!(payloads.len(), 1);
    assert_eq!(payloads[0]["ref"], UAM_BYPASS_RULE_REF);
    assert_eq!(
        payloads[0]["expression"],
        "(http.host eq \"control.example.com\")"
    );
    assert_eq!(
        payloads[0]["action_parameters"]["security_level"],
        "essentially_off"
    );
    server.abort();
    Ok(())
}

#[tokio::test]
async fn matching_managed_rule_is_unchanged_without_writes() -> Result<()> {
    let mut state = MockState::new("under_attack");
    state.ruleset = Some(json!({
        "id": "rs-1",
        "rules": [managed_rule("(http.host eq \"control.example.com\")")]
    }));
    let state = Arc::new(state);
    let (client, server) = spawn(Arc::clone(&state)).await?;
    let outcome = client
        .ensure_under_attack_exception("zone", &["control.example.com".to_owned()])
        .await?;
    assert_eq!(outcome, RuleOutcome::Unchanged);
    let recorded = calls(&state)?;
    assert!(
        !recorded
            .iter()
            .any(|call| call.starts_with("POST ") || call.starts_with("PATCH ")),
        "unchanged rule must not be written: {recorded:?}"
    );
    server.abort();
    Ok(())
}

#[tokio::test]
async fn multi_host_expression_is_sorted_and_lowercased() -> Result<()> {
    let state = Arc::new(MockState::new("under_attack"));
    let (client, server) = spawn(Arc::clone(&state)).await?;
    let outcome = client
        .ensure_under_attack_exception(
            "zone",
            &[
                "B.Example.COM".to_owned(),
                "a.example.com".to_owned(),
                "A.EXAMPLE.COM".to_owned(),
            ],
        )
        .await?;
    assert_eq!(outcome, RuleOutcome::Created);
    let payloads = bodies(&state)?;
    let expression = "(http.host in {\"a.example.com\" \"b.example.com\"})";
    assert_eq!(payloads[0]["rules"][0]["expression"], expression);
    assert_eq!(
        under_attack_host_expression(&["B.Example.COM".to_owned(), "a.example.com".to_owned()]),
        expression
    );
    assert_eq!(under_attack_host_expression(&[]), "");
    assert_eq!(
        under_attack_host_expression(&["   ".to_owned(), "\t".to_owned()]),
        ""
    );
    server.abort();
    Ok(())
}
