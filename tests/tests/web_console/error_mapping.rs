//! Structured error mapping contract: every console rejection carries the
//! full `{ "error", "code", "field", "title", "detail", "remediation" }`
//! schema, including OS-level failures and malformed user input.

use std::os::unix::fs::PermissionsExt;
use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use homelab_tests::TestEnv;
use serde_json::{Value, json};

use super::common::{ImageDeployer, app, call, context, request};

/// Asserts the frozen six-key error schema with the right value kinds.
fn assert_error_schema(body: &Value) -> Result<()> {
    for key in ["error", "code", "field", "title", "detail", "remediation"] {
        assert!(
            body.get(key).is_some(),
            "the error body must carry the '{key}' key"
        );
    }
    assert!(body["error"].as_str().is_some(), "error must be a string");
    assert!(body["code"].as_str().is_some(), "code must be a string");
    assert!(body["title"].as_str().is_some(), "title must be a string");
    assert!(body["detail"].as_str().is_some(), "detail must be a string");
    assert!(
        body["remediation"].as_str().is_some(),
        "remediation must be a string"
    );
    assert!(
        body["field"].is_null() || body["field"].as_str().is_some(),
        "field must be null or a string"
    );
    Ok(())
}

/// An unreadable journal directory must surface `Permission denied
/// (os error 13)` through the structured schema instead of an opaque
/// failure, on both the pending scan and the discard endpoint.
#[tokio::test]
async fn permission_denied_maps_to_structured_os_error() -> Result<()> {
    if hl_core::process_is_root() {
        return Ok(());
    }
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let listed_request = request("GET", "/api/wizard/pending", Some("test-token"), None)?;
    let discard_request = request(
        "POST",
        "/api/wizard/pending/discard",
        Some("test-token"),
        Some(json!({ "id": "web-test" })),
    )?;

    let dir = env.layout().transactions_dir();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000))?;
    let listed = call(&app, listed_request).await;
    let discarded = call(&app, discard_request).await;
    // Restore the mode before any assertion so temp cleanup stays possible.
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755))?;

    let (status, body) = listed?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_error_schema(&body)?;
    assert_eq!(body["code"], "invalid_request");
    assert_eq!(body["field"], Value::Null);
    let error = body["error"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("error message missing"))?;
    assert!(
        error.contains("Permission denied") && error.contains("os error 13"),
        "the mapping must surface the OS permission failure: {error}"
    );
    assert!(
        body["detail"]
            .as_str()
            .is_some_and(|text| text.contains("os error 13")),
        "detail must carry the same OS reason"
    );

    let (status, body) = discarded?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_error_schema(&body)?;
    assert_eq!(body["code"], "invalid_request");
    assert!(
        body["detail"]
            .as_str()
            .is_some_and(|text| text.contains("os error 13")),
        "the discard scan must map the same permission failure"
    );
    Ok(())
}

/// A malformed regex must answer 400 with the `invalid_regex` code, the
/// `pattern` field, and a remediation naming the substring fallback.
#[tokio::test]
async fn invalid_regex_maps_to_actionable_400() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request(
            "GET",
            "/api/logs?stack=web_app&pattern=%5B&mode=regex",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_error_schema(&body)?;
    assert_eq!(body["code"], "invalid_regex");
    assert_eq!(body["field"], "pattern");
    assert_eq!(body["title"], "Invalid regular expression");
    assert!(
        body["remediation"]
            .as_str()
            .is_some_and(|text| text.contains("substring")),
        "the remediation must offer the safe substring fallback"
    );
    assert!(
        body["error"]
            .as_str()
            .is_some_and(|text| text.contains("regular expression")),
        "the error message must name the regex failure"
    );
    Ok(())
}

/// Invalid input must name the exact request field and restate the
/// accepted bounds in the detail text.
#[tokio::test]
async fn invalid_input_names_the_offending_field() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/presets/password",
            Some("test-token"),
            Some(json!({ "length": 5 })),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_error_schema(&body)?;
    assert_eq!(body["code"], "validation_failed");
    assert_eq!(body["field"], "length");
    assert_eq!(body["title"], "Invalid request");
    assert!(
        body["detail"]
            .as_str()
            .is_some_and(|text| text.contains("between")),
        "detail must restate the accepted length bounds"
    );
    Ok(())
}
