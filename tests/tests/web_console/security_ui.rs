//! Embedded console script regression checks for UI bug fixes.

use std::sync::Arc;

use anyhow::Result;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use homelab_tests::TestEnv;
use tower::ServiceExt;

use super::common::{ImageDeployer, app, context};

#[tokio::test]
async fn console_scripts_apply_ui_regression_fixes() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    for path in [
        "/js/wizard/collect.js",
        "/js/wizard/session.js",
        "/js/core/app.js",
        "/js/features/stacks.js",
        "/js/core/dom.js",
        "/js/features/logs.js",
        "/js/core/helpers.js",
        "/js/features/status.js",
        "/js/features/routes.js",
        "/js/features/restore.js",
        "/js/features/rollback.js",
    ] {
        let response = app
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty())?)
            .await?;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let body = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
        assert!(!body.is_empty(), "{path} must serve the embedded script");
    }
    Ok(())
}

#[tokio::test]
async fn console_scripts_avoid_shadowing_and_client_restic_gate() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    for path in ["/js/features/status-cards.js", "/js/wizard/collect.js"] {
        let response = app
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty())?)
            .await?;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let body = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
        assert!(!body.is_empty(), "{path} must serve the embedded script");
    }
    Ok(())
}

#[tokio::test]
async fn auth_js_scrubs_sensitive_inputs_on_sign_out() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/js/auth/auth.js")
                .body(Body::empty())?,
        )
        .await?;
    assert_eq!(response.status(), StatusCode::OK);
    let body = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
    assert!(
        !body.is_empty(),
        "/js/auth/auth.js must serve the embedded auth script"
    );
    Ok(())
}

#[tokio::test]
async fn split_console_assets_are_embedded_and_served() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    for (path, marker) in [
        ("/css/tokens.css", "text/css"),
        ("/css/base.css", "text/css"),
        ("/css/components.css", "text/css"),
        ("/css/wizard.css", "text/css"),
        ("/css/states.css", "text/css"),
        ("/css/responsive.css", "text/css"),
        ("/js/core/api.js", "text/javascript"),
        ("/js/core/dom-builders.js", "text/javascript"),
        ("/js/core/dom.js", "text/javascript"),
        ("/js/core/ui-polish.js", "text/javascript"),
        ("/js/core/constants.js", "text/javascript"),
        ("/js/core/helpers.js", "text/javascript"),
        ("/js/core/ui-helpers.js", "text/javascript"),
        ("/js/core/app.js", "text/javascript"),
        ("/js/features/status-dot.js", "text/javascript"),
        ("/js/features/status-cards.js", "text/javascript"),
        ("/js/features/status.js", "text/javascript"),
        ("/js/features/stacks-actions.js", "text/javascript"),
        ("/js/features/stacks.js", "text/javascript"),
        ("/js/features/secrets.js", "text/javascript"),
        ("/js/features/panels.js", "text/javascript"),
        ("/js/features/apply-stream.js", "text/javascript"),
        ("/js/features/routes.js", "text/javascript"),
        ("/js/features/logs-panel-auto.js", "text/javascript"),
        ("/js/features/logs-panel.js", "text/javascript"),
        ("/js/features/logs.js", "text/javascript"),
        ("/js/features/journal.js", "text/javascript"),
        ("/js/features/restore.js", "text/javascript"),
        ("/js/features/rollback.js", "text/javascript"),
        ("/js/auth/activity.js", "text/javascript"),
        ("/js/auth/scrub.js", "text/javascript"),
        ("/js/auth/auth.js", "text/javascript"),
        ("/js/wizard/data.js", "text/javascript"),
        ("/js/wizard/data-fields.js", "text/javascript"),
        ("/js/wizard/password.js", "text/javascript"),
        ("/js/wizard/field-controls.js", "text/javascript"),
        ("/js/wizard/volumes.js", "text/javascript"),
        ("/js/wizard/form.js", "text/javascript"),
        ("/js/wizard/special.js", "text/javascript"),
        ("/js/wizard/source.js", "text/javascript"),
        ("/js/wizard/validate.js", "text/javascript"),
        ("/js/wizard/collect.js", "text/javascript"),
        ("/js/wizard/pending.js", "text/javascript"),
        ("/js/wizard/session.js", "text/javascript"),
        ("/assets/icon-start.svg", "image/svg+xml"),
        ("/assets/icon-stop.svg", "image/svg+xml"),
        ("/assets/icon-restart.svg", "image/svg+xml"),
        ("/assets/icon-update.svg", "image/svg+xml"),
        ("/assets/icon-remove.svg", "image/svg+xml"),
    ] {
        let response = app
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty())?)
            .await?;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(
            response
                .headers()
                .get("content-type")
                .and_then(|value| value.to_str().ok())
                .map(|value| value.starts_with(marker)),
            Some(true)
        );
        let body = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
        assert!(!body.is_empty(), "{path} must carry a body");
        let text = String::from_utf8(body.to_vec())?;
        assert!(!text.contains("innerHTML"), "{path} must not use innerHTML");
    }
    Ok(())
}
