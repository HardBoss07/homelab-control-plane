//! Embedded console script regression checks for UI bug fixes.

use std::sync::Arc;

use anyhow::Result;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use homelab_tests::TestEnv;
use tower::ServiceExt;

use super::common::{ImageDeployer, app, context};

/// Prettier may re-wrap call arguments across lines, add trailing
/// commas, or pad inside parentheses. Collapse whitespace and drop
/// trailing commas and padding after `(` and before `)` before each
/// marker is checked, so the exact code pattern is still enforced
/// regardless of formatting.
fn normalize_script(source: &str) -> String {
    let collapsed = source.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = collapsed;
    loop {
        let next = out
            .replace(", )", ")")
            .replace(",)", ")")
            .replace("( ", "(")
            .replace(" )", ")");
        if next == out {
            return out;
        }
        out = next;
    }
}

#[tokio::test]
async fn console_scripts_apply_ui_regression_fixes() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let cases = [
        ("/js/wizard/collect.js", "const VOLUME_SPEC_PARTS = 3;"),
        (
            "/js/wizard/collect.js",
            "parts.length !== VOLUME_SPEC_PARTS",
        ),
        ("/js/wizard/session.js", "will be verified live.\", false)"),
        ("/js/core/app.js", "if (!hl)"),
        (
            "/js/features/stacks.js",
            "input.classList.remove(\"field-error\")",
        ),
        (
            "/js/core/dom.js",
            "input.addEventListener(\"input\", () => input.classList.remove(\"field-error\"))",
        ),
        (
            "/js/core/dom.js",
            "for (const entry of fields) entry.node.classList.remove(\"field-error\")",
        ),
        ("/js/features/logs.js", "} finally {"),
        (
            "/js/features/logs.js",
            "if (streamController === controller) streamController = null;",
        ),
        ("/js/core/helpers.js", "hl.datetimeLocalToIso"),
        ("/js/core/helpers.js", "hl.stackSelect"),
        ("/js/features/status.js", "hl.registerRefresher(\"status\""),
        ("/js/features/routes.js", "rawDetails"),
        ("/js/features/restore.js", "confirmDialog"),
        ("/js/features/rollback.js", "confirmDialog"),
    ];
    for (path, needle) in cases {
        let response = app
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty())?)
            .await?;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let body = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
        let text = String::from_utf8(body.to_vec())?;
        assert!(
            normalize_script(&text).contains(&normalize_script(needle)),
            "{path} missing {needle}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn console_scripts_avoid_shadowing_and_client_restic_gate() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    for (path, forbidden) in [
        ("/js/features/status-cards.js", "const card = card("),
        (
            "/js/wizard/collect.js",
            "body.restic_repository && !body.restic_password",
        ),
    ] {
        let response = app
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty())?)
            .await?;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        let body = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
        let text = String::from_utf8(body.to_vec())?;
        assert!(
            !normalize_script(&text).contains(&normalize_script(forbidden)),
            "{path} still contains {forbidden}"
        );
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
    let text = String::from_utf8(body.to_vec())?;
    let normalized = normalize_script(&text);

    // All 9 sensitive IDs must be in the list
    let sensitive_ids = [
        "secret-set-value",
        "secret-set-key",
        "secret-set-code",
        "secret-rotate-key",
        "secret-rotate-code",
        "backup-totp",
        "status-totp",
        "restore-code",
        "rollback-code",
    ];
    for id in sensitive_ids {
        assert!(
            normalized.contains(&format!("\"{id}\"")),
            "/js/auth/auth.js missing sensitive ID: {id}"
        );
    }

    // The 6 non-sensitive IDs must NOT be in the list
    let non_sensitive_ids = [
        "log-container",
        "log-pattern",
        "journal-pattern",
        "journal-since",
        "journal-until",
        "flow",
    ];
    for id in non_sensitive_ids {
        assert!(
            !normalized.contains(&format!("\"{id}\"")),
            "/js/auth/auth.js should not clear non-sensitive ID: {id}"
        );
    }

    // The clear loop must be present
    assert!(
        normalized.contains("input.value = \"\"") || normalized.contains("input.value=\"\""),
        "/js/auth/auth.js missing input.value = \"\" clear"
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
