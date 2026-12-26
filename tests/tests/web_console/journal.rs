//! Size-rotated event journal and its daemon query endpoint.

use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use homelab_d::{AuditEvent, AuditKind, AuditLogger};
use homelab_tests::TestEnv;

use super::common::{ImageDeployer, app, call, context, request};

const TEST_CAP: u64 = 100;

#[tokio::test]
async fn journal_endpoint_returns_recorded_events() -> Result<()> {
    let env = TestEnv::new()?;
    let context = context(&env, Arc::new(ImageDeployer::default()))?;
    assert!(
        context.audit().path().ends_with("logs/events.jsonl"),
        "journal must live under logs/events.jsonl"
    );
    context.audit().append(&AuditEvent::new(
        AuditKind::Reconcile,
        Some("web_app".to_owned()),
        "reconciled",
    ))?;

    let app = app(context);
    let (status, body) = call(
        &app,
        request("GET", "/api/journal", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["events"].as_array().map(Vec::len), Some(1));
    assert_eq!(body["events"][0]["kind"], "reconcile");
    assert_eq!(body["events"][0]["stack"], "web_app");
    Ok(())
}

#[tokio::test]
async fn journal_endpoint_rejects_invalid_stack_and_mode() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, body) = call(
        &app,
        request("GET", "/api/journal?stack=../bad", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "invalid_request");
    assert!(
        body["error"]
            .as_str()
            .is_some_and(|error| error.contains("invalid stack name"))
    );

    let (status, body) = call(
        &app,
        request(
            "GET",
            "/api/journal?pattern=snapshot&mode=bogus",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "invalid_request");
    assert!(
        body["error"]
            .as_str()
            .is_some_and(|error| error.contains("unknown search mode 'bogus'"))
    );
    Ok(())
}

#[tokio::test]
async fn journal_endpoint_filters_by_stack_kind_window_and_substring() -> Result<()> {
    let env = TestEnv::new()?;
    let context = context(&env, Arc::new(ImageDeployer::default()))?;
    for (timestamp, kind, stack, detail) in [
        (1_000, AuditKind::Backup, "web_app", "nightly snapshot"),
        (2_000, AuditKind::Backup, "db", "nightly snapshot"),
        (3_000, AuditKind::ImageUpdate, "web_app", "pulled digest"),
    ] {
        context.audit().append(&AuditEvent {
            timestamp,
            kind,
            stack: Some(stack.to_owned()),
            actor: None,
            detail: detail.to_owned(),
        })?;
    }
    let app = app(context);
    let (status, body) = call(
        &app,
        request(
            "GET",
            "/api/journal?stack=web_app&kind=backup&since=500&until=2500\
             &pattern=snapshot&mode=substring",
            Some("test-token"),
            None,
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let events = body["events"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("events missing"))?;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["timestamp"], 1_000);
    Ok(())
}

#[test]
fn journal_rotates_at_the_size_cap_and_keeps_one_archive() -> Result<()> {
    let env = TestEnv::new()?;
    let logger = AuditLogger::for_layout(env.layout()).with_max_bytes(TEST_CAP);
    std::fs::create_dir_all(env.layout().logs_dir())?;
    std::fs::write(logger.path(), vec![b'x'; TEST_CAP as usize])?;

    logger.append(&AuditEvent::new(AuditKind::Backup, None, "after rotation"))?;

    assert!(logger.archive_path().is_file(), "archive must be kept");
    assert_eq!(std::fs::metadata(logger.archive_path())?.len(), TEST_CAP);
    logger.append(&AuditEvent::new(AuditKind::Backup, None, "second"))?;
    logger.append(&AuditEvent::new(AuditKind::Backup, None, "third"))?;
    assert_eq!(
        logger.read_all()?.len(),
        3,
        "the live file plus archive keep every retained event"
    );
    let current = std::fs::read_to_string(logger.path())?;
    assert!(
        current.contains("third"),
        "new events stay in the live file"
    );
    Ok(())
}

#[tokio::test]
async fn journal_endpoint_filters_by_derived_severity_level() -> Result<()> {
    let env = TestEnv::new()?;
    let context = context(&env, Arc::new(ImageDeployer::default()))?;
    for (timestamp, kind, detail) in [
        (
            10,
            AuditKind::AutoRollback,
            "deployment failed, rolled back",
        ),
        (20, AuditKind::Reconcile, "cloudflare sync failed"),
        (
            30,
            AuditKind::DriftRepair,
            "repaired local dynamic.yml drift",
        ),
        (40, AuditKind::Backup, "nightly snapshot"),
        (50, AuditKind::ImageUpdate, "debug trace pulled digest"),
    ] {
        context.audit().append(&AuditEvent {
            timestamp,
            kind,
            stack: Some("web_app".to_owned()),
            actor: None,
            detail: detail.to_owned(),
        })?;
    }
    let app = app(context);
    for (level, expected) in [
        ("error", vec![10, 20]),
        ("warn", vec![10, 20, 30]),
        ("info/log", vec![10, 20, 30, 40]),
        ("debug", vec![10, 20, 30, 40, 50]),
        ("all", vec![10, 20, 30, 40, 50]),
    ] {
        let (status, body) = call(
            &app,
            request(
                "GET",
                &format!("/api/journal?level={level}"),
                Some("test-token"),
                None,
            )?,
        )
        .await?;
        assert_eq!(status, StatusCode::OK, "level={level}: {body}");
        let timestamps: Vec<u64> = body["events"]
            .as_array()
            .ok_or_else(|| anyhow::anyhow!("events missing"))?
            .iter()
            .filter_map(|event| event["timestamp"].as_u64())
            .collect();
        assert_eq!(timestamps, expected, "level={level}");
    }

    let (status, body) = call(
        &app,
        request("GET", "/api/journal?level=bogus", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["code"], "invalid_request");
    assert!(
        body["error"]
            .as_str()
            .is_some_and(|error| error.contains("unknown journal level 'bogus'"))
    );
    Ok(())
}
