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

    let html = asset(&app, "/").await?;
    for forbidden in ["theme-toggle", "data-theme-choice", "/theme.js"] {
        assert!(
            !html.contains(forbidden),
            "console still carries {forbidden}"
        );
    }
    let tokens = asset(&app, "/css/tokens.css").await?;
    assert!(tokens.contains("color-scheme: dark;"));
    assert!(tokens.contains("--ds-bg-page: #060607;"));
    for forbidden in ["prefers-color-scheme", "data-theme", "color-scheme: light"] {
        assert!(
            !tokens.contains(forbidden),
            "tokens still carry {forbidden}"
        );
    }
    let styles = asset(&app, "/css/base.css").await?;
    assert!(styles.contains("position: sticky;"));
    assert!(styles.contains("top: 0;"));
    // The header stacking level moved into the token layer; base.css rides
    // the token and tokens.css pins the level at 30.
    assert!(styles.contains("z-index: var(--ds-z-header);"));
    assert!(tokens.contains("--ds-z-header: 30;"));
    assert!(styles.contains("@media (min-width: 1800px)"));
    assert!(styles.contains("margin-inline: auto;"));
    assert!(!styles.contains("max-width: 1100px"));
    assert!(!styles.contains(".theme-toggle"));
    Ok(())
}

#[tokio::test]
async fn layout_wide_tables_chips_and_action_buttons_are_readable() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let components = asset(&app, "/css/components.css").await?;
    for marker in [
        "min-width: 720px;",
        "white-space: nowrap;",
        "font-size: 13px;",
        "padding: 8px 12px;",
        "min-height: 34px;",
        "flex: 0 0 130px;",
    ] {
        assert!(components.contains(marker), "components missing {marker}");
    }
    let tokens = asset(&app, "/css/tokens.css").await?;
    assert!(tokens.contains("--ds-danger: #ff8080;"));
    assert!(tokens.contains("--ds-on-danger: #0e0e10;"));
    let styles = asset(&app, "/css/base.css").await?;
    // The danger action button lives in the base layer; its label rides the
    // on-danger token so the destructive contrast stays intentional.
    assert!(styles.contains("color: var(--ds-on-danger);"));
    assert!(styles.contains("minmax(0, 1.6fr)"));
    Ok(())
}

#[tokio::test]
async fn toast_status_renders_once_and_clears_without_empty_box() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let html = asset(&app, "/").await?;
    assert!(html.contains("id=\"toasts\" class=\"hidden\""));
    let dom = asset(&app, "/js/core/dom.js").await?;
    for marker in [
        "function clearToast()",
        "toastNode.remove()",
        "toastNode = null;",
        "toastBox.classList.add(\"hidden\")",
        "toastBox.classList.remove(\"hidden\")",
        "window.setTimeout(clearToast, TOAST_TTL_MS)",
    ] {
        assert!(dom.contains(marker), "/js/core/dom.js missing {marker}");
    }
    assert!(
        !dom.contains("statusLine.textContent = message"),
        "notify must not mirror the toast into the plain status line"
    );
    let components = asset(&app, "/css/components.css").await?;
    assert!(components.contains("#toasts:empty"));
    // Hiding rides the shared hidden utility in the base layer: dom.js
    // toggles the hidden class on the toast box between notifications.
    let styles = asset(&app, "/css/base.css").await?;
    // Locate the hidden utility rule block and verify it forces display-none
    // without assuming selector and declaration share one line.
    let hidden_start = styles
        .find(".hidden,")
        .expect("base.css is missing the .hidden utility selector");
    let hidden_rule = styles[hidden_start..]
        .split_once('}')
        .map(|(head, _)| head)
        .expect("base.css has an unterminated .hidden rule block");
    assert!(
        hidden_rule.contains("[hidden]") && hidden_rule.contains("display: none !important;"),
        "the .hidden/[hidden] utility must force display: none"
    );
    Ok(())
}

#[tokio::test]
async fn journal_level_status_exit_and_session_assets_are_wired() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let html = asset(&app, "/").await?;
    for marker in [
        "id=\"journal-level\"",
        "value=\"all\"",
        "value=\"error\"",
        "value=\"warn\"",
        "value=\"info\"",
        "value=\"debug\"",
        "INFO/LOG",
    ] {
        assert!(
            html.contains(marker),
            "journal level control missing {marker}"
        );
    }
    let journal = asset(&app, "/js/features/journal.js").await?;
    assert!(journal.contains("params.set(\"level\", level)"));
    assert!(journal.contains("level !== \"all\""));

    let helpers = asset(&app, "/js/core/helpers.js").await?;
    for marker in [
        "containerStatusText",
        "return \"exited (\" + code + \") \" + verdict;",
        "\"FAILED\"",
        "\"OK\"",
    ] {
        assert!(
            helpers.contains(marker),
            "/js/core/helpers.js missing {marker}"
        );
    }

    let api = asset(&app, "/js/core/api.js").await?;
    for marker in [
        "X-Homelab-Passive",
        "x-homelab-session-expires",
        "delete init.passive",
        "updateSessionExpiry",
    ] {
        assert!(api.contains(marker), "/js/core/api.js missing {marker}");
    }
    let logs = asset(&app, "/js/features/logs-panel.js").await?;
    assert!(logs.contains("passive: quiet"));
    let auth = asset(&app, "/js/auth/auth.js").await?;
    for marker in [
        "hlAuthActivity",
        "hlAuthScrub",
        "updateSessionExpiry",
        "Session expired after 30 minutes of inactivity.",
    ] {
        assert!(auth.contains(marker), "/js/auth/auth.js missing {marker}");
    }
    let activity = asset(&app, "/js/auth/activity.js").await?;
    for marker in ["SESSION_PATH", "pointerdown", "keydown", "deps.expired()"] {
        assert!(
            activity.contains(marker),
            "/js/auth/activity.js missing {marker}"
        );
    }
    let scrub = asset(&app, "/js/auth/scrub.js").await?;
    assert!(scrub.contains("hlAuthScrub"));
    assert!(scrub.contains("clear:"));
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
