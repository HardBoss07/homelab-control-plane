//! Structured API error redaction, guidance, and status mapping.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use axum::http::{StatusCode, header};
use axum::response::Response;
use hl_backup::BackupError;
use hl_core::CoreError;
use hl_wizard::WizardError;
use homelab_tests::TestEnv;
use serde_json::Value;
use tower::ServiceExt;

use super::common::{ImageDeployer, app, context, request};

const AGE_SECRET: &str = "AGE-SECRET-KEY-1QYQSZQGPQYQSZQGPQYQSZQGPQYQSZQGPQYQSZQGPQYQSZQGPQYQSZQG";
const AGE_RECIPIENT: &str = "age1qyqszqgpqyqszqgpqyqszqgpqyqszqgpqyqszqgpqyqszqgpqyqszqg";
const BASE64_SECRET: &str = "dG9wLXNlY3JldC10b2tlbi12YWx1ZS0xMjM0NTY3ODkw";
const BARE_HEX_SECRET: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const SHA256_DIAGNOSTIC: &str =
    "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const RESTIC_DATA_DIAGNOSTIC: &str =
    "data/ab/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const RESTIC_INDEX_DIAGNOSTIC: &str =
    "index/cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
const RESTIC_SNAPSHOTS_DIAGNOSTIC: &str =
    "snapshots/dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd";
const SNAPSHOT_DIAGNOSTIC: &str = "snapshot dddddddd";
const PACK_DIAGNOSTIC: &str =
    "pack eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";

async fn body_json(response: Response) -> Result<Value> {
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

#[tokio::test]
async fn error_and_detail_share_redaction_and_diagnostics_stay_readable() -> Result<()> {
    let message = format!(
        "failed {AGE_SECRET} {AGE_RECIPIENT} {BASE64_SECRET} {BARE_HEX_SECRET} \
         digest {SHA256_DIAGNOSTIC} path {RESTIC_DATA_DIAGNOSTIC} \
         {RESTIC_INDEX_DIAGNOSTIC} {RESTIC_SNAPSHOTS_DIAGNOSTIC} \
         {SNAPSHOT_DIAGNOSTIC} {PACK_DIAGNOSTIC}"
    );
    let response = homelab_d::web::test_api_error_response(
        StatusCode::BAD_REQUEST,
        "invalid_request",
        message,
    );
    let body = body_json(response).await?;
    let error = body["error"].as_str().context("error string missing")?;
    let detail = body["detail"].as_str().context("detail string missing")?;
    assert_eq!(
        error, detail,
        "error and detail must be redacted identically"
    );
    for secret in [AGE_SECRET, AGE_RECIPIENT, BASE64_SECRET, BARE_HEX_SECRET] {
        assert!(!error.contains(secret), "secret leaked: {secret}");
        assert!(error.contains("<redacted>"));
    }
    for diagnostic in [
        SHA256_DIAGNOSTIC,
        RESTIC_DATA_DIAGNOSTIC,
        RESTIC_INDEX_DIAGNOSTIC,
        RESTIC_SNAPSHOTS_DIAGNOSTIC,
        SNAPSHOT_DIAGNOSTIC,
        PACK_DIAGNOSTIC,
    ] {
        assert!(
            error.contains(diagnostic),
            "diagnostic redacted: {diagnostic}: {error}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn key_error_codes_have_specific_guidance() -> Result<()> {
    let exists = homelab_d::web::test_api_error_response(
        StatusCode::CONFLICT,
        "key_exists",
        "secret key 'X' already exists; rotate it instead of overwriting",
    );
    assert_eq!(exists.status(), StatusCode::CONFLICT);
    let exists = body_json(exists).await?;
    assert_eq!(exists["code"], "key_exists");
    assert_eq!(exists["title"], "Secret key already exists");
    let exists_remediation = exists["remediation"]
        .as_str()
        .context("missing remediation")?;
    assert!(exists_remediation.contains("not overwritten"));
    assert!(exists_remediation.contains("rotate"));

    let missing = homelab_d::web::test_api_error_response(
        StatusCode::NOT_FOUND,
        "key_not_found",
        "secret key 'X' does not exist; store it with set first",
    );
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    let missing = body_json(missing).await?;
    assert_eq!(missing["code"], "key_not_found");
    assert_eq!(missing["title"], "Secret key not found");
    let missing_remediation = missing["remediation"]
        .as_str()
        .context("missing remediation")?;
    assert!(missing_remediation.contains("set"));
    assert!(missing_remediation.contains("rotating"));
    Ok(())
}

#[tokio::test]
async fn backup_and_wizard_errors_map_by_failure_class() -> Result<()> {
    let io_error = || BackupError::Io {
        path: PathBuf::from("/tmp/backup"),
        source: io::Error::other("disk failure"),
    };
    for (error, expected) in [
        (
            BackupError::MissingCredential("restic repository".to_owned()),
            StatusCode::BAD_REQUEST,
        ),
        (
            BackupError::DuplicateEnvKey {
                key: "K".to_owned(),
                first: PathBuf::from("a"),
                second: PathBuf::from("b"),
            },
            StatusCode::CONFLICT,
        ),
        (
            BackupError::BackupBusy {
                path: PathBuf::from("/tmp/lock"),
            },
            StatusCode::CONFLICT,
        ),
        (io_error(), StatusCode::INTERNAL_SERVER_ERROR),
        (
            BackupError::CommandFailed {
                stack: "web_app".to_owned(),
                program: "restic".to_owned(),
                detail: "exit 1".to_owned(),
            },
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    ] {
        let response = homelab_d::web::test_backup_error_response(error);
        assert_eq!(response.status(), expected);
    }

    let wizard_io = WizardError::Io {
        path: PathBuf::from("/tmp/journal"),
        source: io::Error::other("disk failure"),
    };
    for (error, expected) in [
        (
            WizardError::Validation("bad input".to_owned()),
            StatusCode::BAD_REQUEST,
        ),
        (
            WizardError::MissingPrerequisite("missing".to_owned()),
            StatusCode::BAD_REQUEST,
        ),
        (
            WizardError::InvalidTransition("wrong step".to_owned()),
            StatusCode::CONFLICT,
        ),
        (wizard_io, StatusCode::INTERNAL_SERVER_ERROR),
        (
            WizardError::Core(CoreError::Validation("invalid".to_owned())),
            StatusCode::BAD_REQUEST,
        ),
        (
            WizardError::Core(CoreError::Io {
                path: PathBuf::from("/tmp/manifest"),
                source: io::Error::other("disk failure"),
            }),
            StatusCode::INTERNAL_SERVER_ERROR,
        ),
    ] {
        let response = homelab_d::web::test_wizard_error_response(error);
        assert_eq!(response.status(), expected);
    }
    Ok(())
}

#[tokio::test]
async fn stacks_list_returns_500_when_preset_catalog_fails() -> Result<()> {
    let env = TestEnv::new()?;
    let presets_dir = env.layout().presets_dir();
    std::fs::create_dir_all(&presets_dir)?;
    std::fs::write(presets_dir.join("broken.toml"), "not = [valid")?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let response = app
        .oneshot(request("GET", "/api/stacks", Some("test-token"), None)?)
        .await?;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(
        response
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok()),
        Some("application/json")
    );
    let body = body_json(response).await?;
    assert_eq!(body["code"], "internal");
    for key in ["error", "code", "field", "title", "detail", "remediation"] {
        assert!(body.get(key).is_some(), "missing schema key {key}");
    }
    Ok(())
}
