//! CLI-parity endpoints: structured extractor errors, stack inventory,
//! doctor, password generation, and secret validation gates.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware;
use axum::response::Response;
use axum::routing::get;
use homelab_tests::TestEnv;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::common::{ImageDeployer, app, call, context, request};

#[tokio::test]
async fn extractor_rejections_are_structured_json() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request("GET", "/api/journal?since=abc", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_ne!(
        body,
        Value::Null,
        "rejection body must be JSON, not plain text"
    );
    assert_eq!(body["code"], "invalid_request");
    assert_eq!(body["field"], Value::Null);
    assert!(body["error"].is_string());
    Ok(())
}

/// Serves one non-2xx response that already carries a mixed-case JSON
/// content type, so the middleware must pass it through untouched.
async fn upstream_json_error() -> Response {
    let builder = Response::builder().status(StatusCode::BAD_REQUEST).header(
        header::CONTENT_TYPE,
        HeaderValue::from_static("Application/JSON"),
    );
    builder
        .body(Body::from(r#"{"detail":"upstream refused"}"#))
        .expect("status and header are valid")
}

#[tokio::test]
async fn structured_error_content_type_matching_is_case_insensitive() -> Result<()> {
    let app = Router::new()
        .route("/upstream-json", get(upstream_json_error))
        .layer(middleware::from_fn(homelab_d::web::structured_errors));

    let response = app
        .oneshot(
            Request::builder()
                .uri("/upstream-json")
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok()),
        Some("Application/JSON"),
        "an already-structured JSON error must not be re-wrapped"
    );
    let body = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
    assert_eq!(
        String::from_utf8(body.to_vec())?,
        r#"{"detail":"upstream refused"}"#,
        "the original JSON body must pass through byte for byte"
    );
    Ok(())
}

#[tokio::test]
async fn stacks_endpoint_lists_inventory_and_requires_auth() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request("GET", "/api/stacks", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let stacks = body["stacks"].as_array().context("stacks array missing")?;
    assert!(stacks.iter().any(|stack| stack["name"] == "web_app"));

    let (status, body) = call(&app, request("GET", "/api/stacks", None, None)?).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], "unauthorized");
    Ok(())
}

#[tokio::test]
async fn password_generation_is_guarded_and_not_cached() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/presets/password",
            Some("test-token"),
            Some(json!({})),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert!(body["password"].is_string(), "a password must come back");

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/presets/password",
            Some("test-token"),
            Some(json!({"length": 5})),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "validation_failed");
    assert_eq!(body["field"], "length");

    let response = app
        .oneshot(request(
            "POST",
            "/api/presets/password",
            Some("test-token"),
            Some(json!({})),
        )?)
        .await?;
    assert_eq!(
        response
            .headers()
            .get("cache-control")
            .and_then(|value| value.to_str().ok()),
        Some("no-store"),
        "generated passwords must never be cached"
    );
    Ok(())
}

#[tokio::test]
async fn doctor_reports_checks_without_fixtures() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request("GET", "/api/doctor", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let checks = body["checks"].as_array().context("checks array missing")?;
    assert!(!checks.is_empty(), "doctor must always run its check list");
    assert!(body["healthy"].is_boolean());
    Ok(())
}

#[tokio::test]
async fn stack_removal_requires_exact_confirmation() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/stacks/web_app/remove",
            Some("test-token"),
            Some(json!({"code": "123456", "confirm": "typo"})),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "validation_failed");
    assert_eq!(body["field"], "confirm");
    Ok(())
}

#[tokio::test]
async fn secret_endpoints_validate_before_touching_the_vault() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    // Rotation always demands a TOTP code first.
    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/secrets/rotate",
            Some("test-token"),
            Some(json!({"scope": "admin", "key": "CF_API_TOKEN"})),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["field"], "totp");

    // A malformed key name never reaches the vault.
    let (status, body) = call(
        &app,
        request(
            "POST",
            "/api/secrets/set",
            Some("test-token"),
            Some(json!({"scope": "admin", "key": "bad key!", "value": "secret"})),
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["field"], "key");
    Ok(())
}
