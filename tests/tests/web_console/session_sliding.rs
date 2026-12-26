//! Rolling 30-minute session inactivity window: active user requests slide
//! the expiry and refresh the cookie, while passive background polls never
//! extend the window.

use std::sync::Arc;

use anyhow::{Context, Result, anyhow};
use axum::http::StatusCode;
use homelab_d::web::session_store::{SESSION_IDLE_TTL_SECS, SessionStore};
use homelab_tests::TestEnv;

use super::common::{
    ImageDeployer, call_headers, context, cookie_header, request_with_headers, set_cookie,
    web_state,
};

fn expiry_header(headers: &axum::http::HeaderMap) -> Option<u64> {
    headers
        .get("x-homelab-session-expires")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
}

fn max_age(cookie: &str) -> Option<u64> {
    cookie
        .split(';')
        .map(str::trim)
        .find_map(|part| part.strip_prefix("Max-Age="))
        .and_then(|value| value.parse::<u64>().ok())
}

#[test]
fn idle_ttl_is_thirty_minutes_and_passive_lookup_does_not_slide() -> Result<()> {
    assert_eq!(SESSION_IDLE_TTL_SECS, 1_800);
    let mut store = SessionStore::default();
    let created = store.create(100);
    let token = created.token.clone();
    let info = store
        .lookup_passive(token.as_str(), 500)
        .context("live session must resolve passively")?;
    assert_eq!(
        info.last_seen, 100,
        "passive lookup must not touch last_seen"
    );
    assert_eq!(info.expires_at, 100 + SESSION_IDLE_TTL_SECS);
    let slid = store
        .lookup(token.as_str(), 600)
        .context("active lookup must resolve")?;
    assert_eq!(slid.last_seen, 600, "active lookup slides last_seen");
    assert_eq!(slid.expires_at, 600 + SESSION_IDLE_TTL_SECS);
    let checked = store
        .lookup_passive(token.as_str(), 600 + SESSION_IDLE_TTL_SECS - 1)
        .context("session before the idle boundary must resolve")?;
    assert_eq!(checked.last_seen, 600, "passive lookup must not slide");
    assert!(
        store
            .lookup_passive(token.as_str(), 600 + SESSION_IDLE_TTL_SECS)
            .is_none(),
        "passive lookup must reject a session at the idle boundary"
    );
    Ok(())
}

#[tokio::test]
async fn passive_poll_does_not_slide_and_active_request_refreshes_cookie() -> Result<()> {
    let env = TestEnv::new()?;
    let state = web_state(context(&env, Arc::new(ImageDeployer::default()))?);
    let app = homelab_d::web_router(Arc::clone(&state));
    let now = homelab_d::clock::now_unix();
    let created = {
        let mut sessions = state.auth_sessions().lock().await;
        sessions.create(now.saturating_sub(SESSION_IDLE_TTL_SECS - 60))
    };
    let token = created.token.clone();
    let initial_expiry = created.info.expires_at;
    let cookie = cookie_header(token.as_str());

    let (status, _, headers) = call_headers(
        &app,
        request_with_headers(
            "GET",
            "/api/status",
            &[
                ("cookie", cookie.clone()),
                ("x-homelab-passive", "1".to_owned()),
            ],
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "passive poll must authenticate");
    assert_eq!(expiry_header(&headers), None);
    assert!(
        set_cookie(&headers).is_empty(),
        "passive poll must not refresh the cookie"
    );
    let after_passive = state
        .auth_sessions()
        .lock()
        .await
        .lookup_passive(token.as_str(), now)
        .context("passive session must still resolve")?;
    assert_eq!(after_passive.expires_at, initial_expiry);
    assert_eq!(after_passive.last_seen, created.info.last_seen);

    let (status, _, headers) = call_headers(
        &app,
        request_with_headers("GET", "/api/routes", &[("cookie", cookie)])?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    let refreshed = set_cookie(&headers);
    assert!(refreshed.starts_with("hl-session="));
    let age = max_age(&refreshed).context("slid cookie must carry Max-Age")?;
    assert!(
        age > SESSION_IDLE_TTL_SECS - 5 && age <= SESSION_IDLE_TTL_SECS,
        "slid cookie Max-Age was {age}"
    );
    let slid = expiry_header(&headers).context("active response misses session expiry")?;
    assert!(
        slid > initial_expiry,
        "active request must slide the expiry"
    );
    assert!(
        slid + 2 >= now + SESSION_IDLE_TTL_SECS,
        "active expiry must be roughly now plus 30 minutes: {slid}"
    );
    Ok(())
}

#[tokio::test]
async fn session_endpoint_reports_the_slid_expiry_window() -> Result<()> {
    let env = TestEnv::new()?;
    let state = web_state(context(&env, Arc::new(ImageDeployer::default()))?);
    let app = homelab_d::web_router(Arc::clone(&state));
    let now = homelab_d::clock::now_unix();
    let created = {
        let mut sessions = state.auth_sessions().lock().await;
        sessions.create(now.saturating_sub(SESSION_IDLE_TTL_SECS - 120))
    };
    let token = created.token.clone();
    let cookie = cookie_header(token.as_str());
    let (status, body, headers) = call_headers(
        &app,
        request_with_headers("GET", "/api/auth/session", &[("cookie", cookie)])?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["authenticated"], true);
    let reported = body["expires_at"]
        .as_u64()
        .ok_or_else(|| anyhow!("session expiry missing from body"))?;
    assert!(
        reported + 2 >= now + SESSION_IDLE_TTL_SECS,
        "session endpoint must report the refreshed expiry: {reported}"
    );
    assert_eq!(expiry_header(&headers), Some(reported));
    let age = max_age(&set_cookie(&headers)).context("session refresh cookie missing")?;
    assert!(age > SESSION_IDLE_TTL_SECS - 5 && age <= SESSION_IDLE_TTL_SECS);
    Ok(())
}

#[tokio::test]
async fn csrf_rejected_mutation_and_bearer_request_do_not_slide_cookie() -> Result<()> {
    let env = TestEnv::new()?;
    let state = web_state(context(&env, Arc::new(ImageDeployer::default()))?);
    let app = homelab_d::web_router(Arc::clone(&state));
    let now = homelab_d::clock::now_unix();
    let created = {
        let mut sessions = state.auth_sessions().lock().await;
        sessions.create(now.saturating_sub(SESSION_IDLE_TTL_SECS - 120))
    };
    let token = created.token.clone();
    let initial_last_seen = created.info.last_seen;
    let initial_expiry = created.info.expires_at;
    let cookie = cookie_header(token.as_str());

    let (status, _, headers) = call_headers(
        &app,
        request_with_headers(
            "POST",
            "/api/auth/logout",
            &[
                ("cookie", cookie.clone()),
                ("origin", "https://evil.example".to_owned()),
            ],
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(set_cookie(&headers).is_empty());
    let after_csrf = state
        .auth_sessions()
        .lock()
        .await
        .lookup_passive(token.as_str(), now)
        .context("session must remain valid after rejected CSRF")?;
    assert_eq!(after_csrf.last_seen, initial_last_seen);
    assert_eq!(after_csrf.expires_at, initial_expiry);

    let (status, _, headers) = call_headers(
        &app,
        request_with_headers(
            "GET",
            "/api/routes",
            &[
                ("cookie", cookie),
                ("authorization", "Bearer test-token".to_owned()),
            ],
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(expiry_header(&headers), None);
    assert!(set_cookie(&headers).is_empty());
    let after_bearer = state
        .auth_sessions()
        .lock()
        .await
        .lookup_passive(token.as_str(), now)
        .context("session must remain valid after bearer request")?;
    assert_eq!(after_bearer.last_seen, initial_last_seen);
    assert_eq!(after_bearer.expires_at, initial_expiry);
    Ok(())
}
