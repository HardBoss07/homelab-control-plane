//! Console response security headers and CSP nonce binding.

use std::sync::Arc;

use anyhow::{Context, Result};
use axum::body::Body;
use axum::http::{Request, StatusCode};
use homelab_tests::TestEnv;
use tower::ServiceExt;

use homelab_d::web::AUTH_MAX_FAILURES;

use super::common::{ImageDeployer, app, call, context, request};

/// Collapses whitespace runs so Prettier line wraps cannot break exact
/// matches, and unifies the `... />` and `.../>` self-closing forms.
fn normalize_html(html: &str) -> String {
    let collapsed = html.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.replace(" />", "/>")
}

/// True when one opening `<script>` tag carries every attribute, so
/// attribute order and wrapping cannot hide a required binding.
fn script_tag_carries(html: &str, attrs: &[&str]) -> bool {
    html.match_indices("<script")
        .map(|(start, _)| &html[start..])
        .filter_map(|tag| tag.split_once('>').map(|(head, _)| head))
        .any(|head| attrs.iter().all(|attr| head.contains(attr)))
}

#[tokio::test]
async fn console_responses_carry_security_headers_and_bound_nonce() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let response = app
        .oneshot(Request::builder().uri("/").body(Body::empty())?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);

    let headers = response.headers();
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(ToOwned::to_owned)
    };
    assert_eq!(header("x-content-type-options").as_deref(), Some("nosniff"));
    assert_eq!(header("referrer-policy").as_deref(), Some("no-referrer"));
    assert_eq!(header("x-frame-options").as_deref(), Some("DENY"));
    assert_eq!(header("cache-control").as_deref(), Some("no-store"));

    let csp = header("content-security-policy").context("missing CSP header")?;
    assert!(csp.contains("default-src 'none'"));
    assert!(csp.contains("frame-ancestors 'none'"));
    let nonce = csp
        .split("'nonce-")
        .nth(1)
        .and_then(|rest| rest.split('\'').next())
        .context("CSP carries no nonce")?
        .to_owned();
    assert_eq!(nonce.len(), 32, "nonce must be a 16-byte hex value");

    let body = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
    let body = String::from_utf8(body.to_vec())?;
    let html = normalize_html(&body);
    let nonce_attr = format!("nonce=\"{nonce}\"");
    assert!(
        script_tag_carries(&html, &[nonce_attr.as_str(), "src=\"/app.js\""]),
        "console must load /app.js with the bound CSP nonce"
    );
    assert!(
        script_tag_carries(&html, &[nonce_attr.as_str(), "src=\"/wizard.js\""]),
        "console must load /wizard.js with the bound CSP nonce"
    );
    // Prettier may self-close the void link with or without a space before `/>`.
    assert!(
        html.contains("<link rel=\"stylesheet\" href=\"/styles.css\">")
            || html.contains("<link rel=\"stylesheet\" href=\"/styles.css\"/>"),
        "console must link the /styles.css stylesheet"
    );
    assert!(!body.contains("__CSP_NONCE__"));
    assert!(!body.contains("event-json"), "raw JSON editor must be gone");
    assert!(
        !body.contains("onclick="),
        "no inline event handlers allowed"
    );
    assert!(
        !body.contains("style="),
        "no inline style attributes allowed"
    );
    assert!(!body.contains("<style"), "no inline style blocks allowed");
    assert!(
        csp.contains("script-src 'self'"),
        "split assets load from self"
    );
    Ok(())
}

#[tokio::test]
async fn console_exposes_restore_journal_and_status_views() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let response = app
        .oneshot(Request::builder().uri("/").body(Body::empty())?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK);

    let body = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
    let body = String::from_utf8(body.to_vec())?;
    // Attributes match independently; collapsing only absorbs Prettier wraps.
    let html = normalize_html(&body);

    for view in ["restore", "journal", "status"] {
        assert!(
            html.contains(&format!("data-view=\"{view}\"")),
            "missing nav button for {view}"
        );
        assert!(
            html.contains(&format!("id=\"view-{view}\"")),
            "missing section for {view}"
        );
    }

    for id in [
        "restore-stack",
        "load-snapshots",
        "restore-snapshot",
        "restore-actor",
        "restore-code",
        "do-restore",
        "restore-output",
        "journal-stack",
        "journal-kind",
        "journal-pattern",
        "journal-mode",
        "journal-since",
        "journal-until",
        "load-journal",
        "journal-output",
        "load-status",
        "status-output",
    ] {
        assert!(
            html.contains(&format!("id=\"{id}\"")),
            "missing element #{id}"
        );
    }

    assert!(!body.contains("onclick="));
    assert!(!body.contains("style="));
    Ok(())
}

#[tokio::test]
async fn repeated_bad_tokens_trigger_a_cooldown() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let (status, _) = call(
        &app,
        request("GET", "/api/routes", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);

    for _ in 0..AUTH_MAX_FAILURES {
        let (status, _) = call(&app, request("GET", "/api/routes", Some("wrong"), None)?).await?;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    let (status, _) = call(
        &app,
        request("GET", "/api/routes", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(
        status,
        StatusCode::TOO_MANY_REQUESTS,
        "valid traffic must be throttled after repeated failures"
    );
    Ok(())
}

#[tokio::test]
async fn bearer_failure_count_survives_a_restart() -> Result<()> {
    let env = TestEnv::new()?;
    let first = app(context(&env, Arc::new(ImageDeployer::default()))?);

    for _ in 0..AUTH_MAX_FAILURES - 1 {
        let (status, _) = call(&first, request("GET", "/api/routes", Some("wrong"), None)?).await?;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }

    let restarted = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, _) = call(
        &restarted,
        request("GET", "/api/routes", Some("wrong"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = call(
        &restarted,
        request("GET", "/api/routes", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(
        status,
        StatusCode::TOO_MANY_REQUESTS,
        "the failure count must survive the restart"
    );
    Ok(())
}

#[tokio::test]
async fn each_console_response_uses_a_fresh_nonce() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    let mut nonces = Vec::new();
    for _ in 0..2 {
        let response = app
            .clone()
            .oneshot(Request::builder().uri("/index.html").body(Body::empty())?)
            .await?;
        let csp = response
            .headers()
            .get("content-security-policy")
            .and_then(|value| value.to_str().ok())
            .context("missing CSP header")?;
        let nonce = csp
            .split("'nonce-")
            .nth(1)
            .and_then(|rest| rest.split('\'').next())
            .context("CSP carries no nonce")?
            .to_owned();
        nonces.push(nonce);
    }
    assert_ne!(nonces[0], nonces[1]);
    Ok(())
}
