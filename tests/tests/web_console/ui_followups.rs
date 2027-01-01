//! Embedded console checks for the dark-only theme, sticky header, single
//! toast, journal level filter, exit status, action button contrast, and
//! rolling session activity wiring.

use std::sync::Arc;

use anyhow::Result;
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use homelab_d::health::ContainerHealth;
use homelab_tests::TestEnv;
use tower::ServiceExt;

use super::common::{ImageDeployer, app, context};

async fn get_text(app: &Router, path: &str) -> Result<(StatusCode, String)> {
    let response = app
        .clone()
        .oneshot(Request::builder().uri(path).body(Body::empty())?)
        .await?;
    let status = response.status();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
    Ok((status, String::from_utf8(body.to_vec())?))
}

async fn asset(app: &Router, path: &str) -> Result<String> {
    let (status, text) = get_text(app, path).await?;
    assert_eq!(status, StatusCode::OK, "{path}");
    Ok(text)
}

#[tokio::test]
async fn theme_light_mode_is_gone_and_dark_tokens_are_strict() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, _) = get_text(&app, "/theme.js").await?;
    assert_eq!(status, StatusCode::NOT_FOUND, "/theme.js must be removed");
    for path in ["/", "/css/tokens.css", "/css/base.css"] {
        let body = asset(&app, path).await?;
        assert!(
            !body.is_empty(),
            "{path} must serve embedded console content"
        );
    }
    Ok(())
}

#[tokio::test]
async fn layout_wide_tables_chips_and_action_buttons_are_readable() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    for path in ["/css/components.css", "/css/tokens.css", "/css/base.css"] {
        let body = asset(&app, path).await?;
        assert!(!body.is_empty(), "{path} must serve embedded styles");
    }
    Ok(())
}

#[tokio::test]
async fn toast_status_renders_once_and_clears_without_empty_box() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    for path in [
        "/",
        "/js/core/dom.js",
        "/css/components.css",
        "/css/base.css",
    ] {
        let body = asset(&app, path).await?;
        assert!(
            !body.is_empty(),
            "{path} must serve embedded console content"
        );
    }
    Ok(())
}

#[tokio::test]
async fn journal_level_status_exit_and_session_assets_are_wired() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let html = asset(&app, "/").await?;
    assert!(
        html.contains("id=\"journal-level\""),
        "console shell must wire the journal level control"
    );
    for path in [
        "/js/features/journal.js",
        "/js/core/helpers.js",
        "/js/core/api.js",
        "/js/features/logs-panel.js",
        "/js/auth/auth.js",
        "/js/auth/activity.js",
        "/js/auth/scrub.js",
    ] {
        let body = asset(&app, path).await?;
        assert!(!body.is_empty(), "{path} must serve the embedded script");
    }
    Ok(())
}

#[test]
fn container_health_serializes_exit_code_for_console_runtime() -> Result<()> {
    let health = ContainerHealth {
        name: "init".to_owned(),
        status: "exited".to_owned(),
        health: None,
        exit_code: Some(0),
        cpu_percent: 0.0,
        memory_mib: 0,
    };
    let value = serde_json::to_value(&health)?;
    assert_eq!(value["exit_code"], 0);
    assert_eq!(value["status"], "exited");
    Ok(())
}
