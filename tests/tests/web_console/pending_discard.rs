//! Interrupted-session discard contract: the journal-only pending list,
//! a clean discard, and structured rejections for bad or missing ids.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::StatusCode;
use homelab_tests::TestEnv;
use serde_json::{Value, json};

use super::common::{ImageDeployer, app, call, context, request};

/// A journal left by a crashed daemon must list as pending with the
/// readable step label, and a discard must delete exactly that journal.
#[tokio::test]
async fn pending_discard_clears_an_interrupted_session() -> Result<()> {
    let env = TestEnv::new()?;
    let journal = app(context(&env, Arc::new(ImageDeployer::default()))?);

    // Start an add-stack session; the journal lands on disk immediately.
    let (status, started) = call(
        &journal,
        request(
            "POST",
            "/api/wizard",
            Some("test-token"),
            Some(json!({ "flow": "add" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let id = started["session_id"]
        .as_str()
        .context("session id missing")?
        .to_owned();

    // A fresh console state sees the journal as interrupted, not active.
    let recovered = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, listed) = call(
        &recovered,
        request("GET", "/api/wizard/pending", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let pending = listed["pending"]
        .as_array()
        .context("pending list missing")?;
    let entry = pending
        .iter()
        .find(|entry| entry["id"] == id)
        .with_context(|| format!("session '{id}' missing from the pending list"))?;
    assert!(
        entry.get("active").is_none(),
        "the pending surface must not leak session activity internals"
    );
    assert!(
        entry.get("flow").is_none(),
        "the pending surface must not leak flow details"
    );
    assert!(
        entry.get("data").is_none(),
        "the pending surface must never expose journal data values"
    );
    let keys: Vec<&str> = entry
        .as_object()
        .context("pending entry must be an object")?
        .keys()
        .map(String::as_str)
        .collect();
    let mut keys = keys;
    keys.sort_unstable();
    assert_eq!(keys, vec!["created_at", "id", "next_step"]);
    assert!(entry["created_at"].as_u64().is_some());
    assert!(entry["next_step"].as_u64().is_some());

    // Discard removes the journal so the recovery scan stays clean.
    let (status, discarded) = call(
        &recovered,
        request(
            "POST",
            "/api/wizard/pending/discard",
            Some("test-token"),
            Some(json!({ "id": id })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(discarded["session_id"], id);
    assert_eq!(discarded["discarded"], true);
    assert!(
        hl_wizard::list_pending_transactions(env.layout())?.is_empty(),
        "the journal file must be gone after a successful discard"
    );
    Ok(())
}

/// Ids that could escape the transactions directory are rejected with the
/// `id` field named; a well-formed id with no journal is a clean 404.
#[tokio::test]
async fn pending_discard_rejects_unsafe_and_unknown_ids() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/wizard/pending/discard",
            Some("test-token"),
            Some(json!({ "id": "../escape" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "validation_failed");
    assert_eq!(body["field"], "id");
    assert_eq!(body["title"], "Invalid request");
    assert!(body["error"].as_str().is_some());
    assert!(body["detail"].as_str().is_some());
    assert!(body["remediation"].as_str().is_some());

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/wizard/pending/discard",
            Some("test-token"),
            Some(json!({ "id": "web-0123456789abcdef" })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["code"], "not_found");
    assert_eq!(body["field"], Value::Null);
    assert!(body["remediation"].as_str().is_some());
    Ok(())
}

/// A body without an id fails the JSON extractor, and the structured
/// middleware must still answer with the full six-key schema.
#[tokio::test]
async fn pending_discard_rejects_a_missing_id_with_the_error_schema() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/wizard/pending/discard",
            Some("test-token"),
            Some(json!({})),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    for key in ["error", "code", "field", "title", "detail", "remediation"] {
        assert!(
            body.get(key).is_some(),
            "the rejection body must carry the '{key}' key"
        );
    }
    assert_eq!(body["code"], "error");
    assert_eq!(body["field"], Value::Null);
    assert!(
        body["error"]
            .as_str()
            .is_some_and(|text| text.contains("id")),
        "the rejection must name the missing field"
    );
    Ok(())
}
