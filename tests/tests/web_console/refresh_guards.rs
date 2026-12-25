//! LEAF-021 regression: every tab-switch refresher drops stale responses.
//!
//! The shared core owns a per-target request-token registry
//! (beginRequest, isCurrentRequest, invalidateRequests). Each of the nine
//! refresher panels captures a token before its await and re-checks it
//! after the response, so an out-of-order response or a response that
//! lands after sign out writes neither the DOM nor an error banner. Sign
//! out invalidates every in-flight request before the session is revoked.
//! The onboarding refresher is implemented in wizard-pending.js and
//! registered by wizard-session.js, so the guard lives in the former.

use std::sync::Arc;

use anyhow::Result;
use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode};
use homelab_tests::TestEnv;
use tower::ServiceExt;

use super::common::{ImageDeployer, app, context};

/// Prettier may re-wrap call arguments across lines. Collapse whitespace
/// and drop trailing commas and padding so the exact code pattern is
/// enforced regardless of formatting, matching security_ui.rs.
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

async fn script(app: Router, path: &str) -> Result<String> {
    let response = app
        .oneshot(Request::builder().uri(path).body(Body::empty())?)
        .await?;
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    let body = axum::body::to_bytes(response.into_body(), 1 << 20).await?;
    Ok(String::from_utf8(body.to_vec())?)
}

#[tokio::test]
async fn refreshers_drop_stale_and_post_sign_out_responses() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);

    // The core owns the token registry: mint, check (latest token AND an
    // authenticated session), and invalidate-all hooks, all exported.
    let core = script(app.clone(), "/core-dom.js").await?;
    for marker in [
        "window.hlCore.beginRequest = beginRequest;",
        "window.hlCore.isCurrentRequest = isCurrentRequest;",
        "window.hlCore.invalidateRequests = invalidateRequests;",
        "requestTokens[target] === seq && window.hlCore.isAuthenticated()",
        "requestTokens[target] += 1",
    ] {
        assert!(
            normalize_script(&core).contains(&normalize_script(marker)),
            "/core-dom.js missing {marker}"
        );
    }

    // Sign out invalidates every in-flight request before revoking the
    // session, so no late render or banner can appear afterwards.
    let auth = script(app.clone(), "/auth.js").await?;
    assert!(
        normalize_script(&auth).contains("hl.invalidateRequests();"),
        "/auth.js signOut must invalidate in-flight requests"
    );

    // The shared stack dropdown helper takes the caller token and drops
    // the select write when a newer refresh or sign-out supersedes it.
    let helpers = script(app.clone(), "/helpers.js").await?;
    assert!(
        normalize_script(&helpers).contains(&normalize_script(
            "hl.stackSelect = async function (selectId, optional, seq)"
        )),
        "/helpers.js stackSelect must accept the caller token"
    );
    assert!(
        normalize_script(&helpers).contains(&normalize_script(
            "if (!hl.isCurrentRequest(selectId, seq)) return;"
        )),
        "/helpers.js stackSelect must drop stale writes"
    );

    // Every refresher panel bails out early when signed out, captures a
    // token per DOM target before its await, and re-checks that token
    // after the response. panels.js carries two refreshers (doctor and
    // plan); wizard-pending.js carries the onboarding refresher.
    let panels: [(&str, &[&str]); 9] = [
        ("/stacks.js", &["stacks", "stacks-presets"]),
        ("/status.js", &["status"]),
        ("/routes.js", &["routes"]),
        ("/panels.js", &["doctor", "plan", "apply-stack"]),
        ("/secrets.js", &["secrets", "secrets-stacks"]),
        ("/journal.js", &["journal-stack"]),
        ("/restore.js", &["restore-stack"]),
        ("/rollback.js", &["rollback-stack"]),
        ("/wizard-pending.js", &["wizard-pending"]),
    ];
    for (path, targets) in panels {
        let text = script(app.clone(), path).await?;
        let normalized = normalize_script(&text);
        assert!(
            normalized.contains(&normalize_script("if (!hl.isAuthenticated()) return;")),
            "{path} must bail out before firing when signed out"
        );
        for target in targets {
            assert!(
                normalized.contains(&normalize_script(&format!("hl.beginRequest(\"{target}\")"))),
                "{path} must capture a token for {target}"
            );
            assert!(
                normalized.contains(&normalize_script(&format!(
                    "hl.isCurrentRequest(\"{target}\", seq)"
                ))),
                "{path} must re-check the {target} token after the response"
            );
        }
    }

    Ok(())
}
