//! Session revocation paths for the operator console: logout kills the
//! server side session and clears the cookie, expired cookies are rejected,
//! cross site cookie requests are refused, and failed logins share the
//! persistent guard cooldown.

use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use homelab_d::{WebState, web::session_store::SESSION_IDLE_TTL_SECS};
use homelab_tests::TestEnv;

use super::common::{
    ImageDeployer, app, call, call_headers, context, cookie_header, request, request_with_headers,
    session_token, set_cookie, web_state,
};

async fn expired_cookie(state: &Arc<WebState>) -> String {
    let stale = state
        .auth_sessions()
        .lock()
        .await
        .create(homelab_d::clock::now_unix().saturating_sub(SESSION_IDLE_TTL_SECS + 1));
    cookie_header(stale.token.as_str())
}
#[tokio::test]
async fn logout_revokes_the_session_and_clears_the_cookie() -> Result<()> {
    let env = TestEnv::new()?;
    let state = web_state(context(&env, Arc::new(ImageDeployer::default()))?);
    let app = homelab_d::web_router(Arc::clone(&state));
    let (_, _, login_headers) = call_headers(
        &app,
        request("POST", "/api/auth/login", Some("test-token"), None)?,
    )
    .await?;
    let cookie = cookie_header(&session_token(&set_cookie(&login_headers)));
    let (status, _, _) = call_headers(
        &app,
        request_with_headers("GET", "/api/routes", &[("cookie", cookie.clone())])?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "a fresh cookie must authenticate");
    let (status, body, headers) = call_headers(
        &app,
        request_with_headers("POST", "/api/auth/logout", &[("cookie", cookie.clone())])?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["logged_out"], true);
    assert_eq!(body["revoked"], true);
    assert!(
        set_cookie(&headers).contains("Max-Age=0"),
        "the browser must forget the cookie"
    );
    let (status, _, _) = call_headers(
        &app,
        request_with_headers("GET", "/api/routes", &[("cookie", cookie)])?,
    )
    .await?;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "a revoked cookie must not work"
    );
    Ok(())
}
#[tokio::test]
async fn logout_is_idempotent_without_a_live_session() -> Result<()> {
    let env = TestEnv::new()?;
    let state = web_state(context(&env, Arc::new(ImageDeployer::default()))?);
    let app = homelab_d::web_router(Arc::clone(&state));
    let expired = expired_cookie(&state).await;
    for headers in [Vec::new(), vec![("cookie", expired.clone())]] {
        let (status, body, response) = call_headers(
            &app,
            request_with_headers("POST", "/api/auth/logout", &headers)?,
        )
        .await?;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["logged_out"], true);
        assert_eq!(body["revoked"], false);
        assert!(set_cookie(&response).contains("Max-Age=0"));
    }
    assert!(
        state.auth_sessions().lock().await.is_empty(),
        "the logout sweep must drop the expired session"
    );
    let blocked = request_with_headers(
        "POST",
        "/api/auth/logout",
        &[("sec-fetch-site", "cross-site".to_owned())],
    )?;
    let (status, _, _) = call_headers(&app, blocked).await?;
    assert_eq!(status, StatusCode::FORBIDDEN);
    Ok(())
}
#[tokio::test]
async fn an_expired_session_is_rejected() -> Result<()> {
    let env = TestEnv::new()?;
    let state = web_state(context(&env, Arc::new(ImageDeployer::default()))?);
    let app = homelab_d::web_router(Arc::clone(&state));
    let expired = expired_cookie(&state).await;
    let (status, _, _) = call_headers(
        &app,
        request_with_headers("GET", "/api/routes", &[("cookie", expired)])?,
    )
    .await?;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "an expired cookie must not authenticate"
    );
    assert!(
        state.auth_sessions().lock().await.is_empty(),
        "the sweep must drop the stale entry"
    );
    Ok(())
}
#[tokio::test]
async fn cross_site_cookie_requests_are_rejected() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, _, _) = call_headers(
        &app,
        request_with_headers(
            "POST",
            "/api/auth/login",
            &[
                ("authorization", "Bearer test-token".to_owned()),
                ("sec-fetch-site", "cross-site".to_owned()),
            ],
        )?,
    )
    .await?;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "cross-site login must be refused"
    );
    let (status, _, _) = call_headers(
        &app,
        request_with_headers(
            "POST",
            "/api/auth/login",
            &[
                ("authorization", "Bearer test-token".to_owned()),
                ("host", "console.example.com".to_owned()),
                ("origin", "https://evil.example.com".to_owned()),
            ],
        )?,
    )
    .await?;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "mismatched origin must be refused"
    );
    let (_, _, login_headers) = call_headers(
        &app,
        request_with_headers(
            "POST",
            "/api/auth/login",
            &[
                ("authorization", "Bearer test-token".to_owned()),
                ("sec-fetch-site", "same-origin".to_owned()),
            ],
        )?,
    )
    .await?;
    let cookie = cookie_header(&session_token(&set_cookie(&login_headers)));
    let (status, _, _) = call_headers(
        &app,
        request_with_headers(
            "POST",
            "/api/auth/logout",
            &[
                ("cookie", cookie.clone()),
                ("sec-fetch-site", "cross-site".to_owned()),
            ],
        )?,
    )
    .await?;
    assert_eq!(
        status,
        StatusCode::FORBIDDEN,
        "cross-site logout must be refused"
    );
    let (status, _, _) = call_headers(
        &app,
        request_with_headers("GET", "/api/routes", &[("cookie", cookie.clone())])?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "a refused logout must not revoke");
    let (status, _, _) = call_headers(
        &app,
        request_with_headers(
            "POST",
            "/api/auth/logout",
            &[
                ("cookie", cookie),
                ("sec-fetch-site", "same-origin".to_owned()),
            ],
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "same-origin logout must be allowed");
    Ok(())
}

#[tokio::test]
async fn wrong_logins_share_the_guard_cooldown() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, body, _) = call_headers(
        &app,
        request("POST", "/api/auth/login", Some("wrong"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(!body.to_string().contains("test-token"));
    let (status, _) = call(&app, request("POST", "/api/auth/login", None, None)?).await?;
    assert_eq!(
        status,
        StatusCode::UNAUTHORIZED,
        "a missing token must be refused"
    );
    let (status, _) = call(
        &app,
        request("GET", "/api/routes", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK, "bearer auth must keep working");
    for _ in 0..homelab_d::web::AUTH_MAX_FAILURES {
        let (status, _) = call(
            &app,
            request("POST", "/api/auth/login", Some("wrong"), None)?,
        )
        .await?;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, _) = call(
        &app,
        request("POST", "/api/auth/login", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(
        status,
        StatusCode::TOO_MANY_REQUESTS,
        "login failures must share the guard's cooldown"
    );
    Ok(())
}
