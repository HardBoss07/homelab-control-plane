//! Cloudflare Under Attack Configuration Rule permission failure behavior.

use std::sync::Arc;

use crate::config_rules_support::{MockState, spawn};
use anyhow::Result;
use hl_ingress::RuleOutcome;
use serde_json::json;

fn managed_rule(expression: &str) -> serde_json::Value {
    json!({
        "id": "managed-1",
        "ref": hl_ingress::UAM_BYPASS_RULE_REF,
        "description": "homelab-control-plane: exempt admin console and webhooks from Under Attack mode",
        "expression": expression,
        "action": "set_config",
        "action_parameters": { "security_level": "essentially_off" },
        "enabled": true
    })
}

#[tokio::test]
async fn missing_permissions_on_security_level_returns_non_fatal_outcome() -> Result<()> {
    let mut state = MockState::new("under_attack");
    state.security_forbidden = true;
    let state = Arc::new(state);
    let (client, server) = spawn(Arc::clone(&state)).await?;
    let outcome = client
        .ensure_under_attack_exception("zone", &["control.example.com".to_owned()])
        .await?;
    assert_eq!(outcome, RuleOutcome::MissingPermissions);
    server.abort();
    Ok(())
}

#[tokio::test]
async fn missing_permissions_on_ruleset_read_returns_non_fatal_outcome() -> Result<()> {
    let mut state = MockState::new("under_attack");
    state.ruleset_forbidden = true;
    let state = Arc::new(state);
    let (client, server) = spawn(Arc::clone(&state)).await?;
    let outcome = client
        .ensure_under_attack_exception("zone", &["control.example.com".to_owned()])
        .await?;
    assert_eq!(outcome, RuleOutcome::MissingPermissions);
    server.abort();
    Ok(())
}

#[tokio::test]
async fn missing_permissions_on_create_ruleset_post_returns_non_fatal_outcome() -> Result<()> {
    let mut state = MockState::new("under_attack");
    state.writes_forbidden = true;
    let state = Arc::new(state);
    let (client, server) = spawn(Arc::clone(&state)).await?;
    let outcome = client
        .ensure_under_attack_exception("zone", &["control.example.com".to_owned()])
        .await?;
    assert_eq!(outcome, RuleOutcome::MissingPermissions);
    server.abort();
    Ok(())
}

#[tokio::test]
async fn missing_permissions_on_rule_post_and_patch_return_non_fatal_outcome() -> Result<()> {
    let mut create = MockState::new("under_attack");
    create.writes_forbidden = true;
    create.ruleset = Some(json!({ "id": "rs-1", "rules": [] }));
    let create_state = Arc::new(create);
    let (client, server) = spawn(Arc::clone(&create_state)).await?;
    assert_eq!(
        client
            .ensure_under_attack_exception("zone", &["control.example.com".to_owned()])
            .await?,
        RuleOutcome::MissingPermissions
    );
    server.abort();

    let mut patch = MockState::new("under_attack");
    patch.writes_forbidden = true;
    patch.ruleset = Some(json!({
        "id": "rs-1",
        "rules": [managed_rule("(http.host eq \"old.example.com\")")]
    }));
    let patch_state = Arc::new(patch);
    let (client, server) = spawn(Arc::clone(&patch_state)).await?;
    assert_eq!(
        client
            .ensure_under_attack_exception("zone", &["control.example.com".to_owned()])
            .await?,
        RuleOutcome::MissingPermissions
    );
    server.abort();
    Ok(())
}
