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
    let cases = [
        ("/wizard.js", "const VOLUME_SPEC_PARTS = 3;"),
        ("/wizard.js", "parts.length !== VOLUME_SPEC_PARTS"),
        ("/wizard.js", "will be verified live.\", false)"),
        ("/app.js", "if (!hl)"),
        ("/stacks.js", "input.classList.remove(\"field-error\")"),
        (
            "/core.js",
            "input.addEventListener(\"input\", () => input.classList.remove(\"field-error\"))",
        ),
        (
            "/core.js",
            "for (const entry of fields) entry.node.classList.remove(\"field-error\")",
        ),
        ("/panels.js", "} finally {"),
        (
            "/panels.js",
            "if (streamController === controller) streamController = null;",
        ),
    ];
    for (path, needle) in cases {
        let response = app
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty())?)
            .await?;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let body = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
        let text = String::from_utf8(body.to_vec())?;
        assert!(text.contains(needle), "{path} missing {needle}");
    }
    Ok(())
}
