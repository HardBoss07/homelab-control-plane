//! Session cookie grants for the operator console: login hands out a
//! hardened cookie, the HTTPS variant demands `Secure`, no response leaks
//! the bearer token, and the session endpoint reports each credential's
//! lifetime.

use std::sync::Arc;

use anyhow::Result;
use axum::http::StatusCode;
use homelab_d::web::session_store::SESSION_TOKEN_LEN;
use homelab_tests::TestEnv;

use super::common::{
    ImageDeployer, app, call_headers, context, cookie_header, request, request_with_headers,
    session_token, set_cookie,
};

#[tokio::test]
async fn login_grants_a_hardened_session_cookie() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, body, headers) = call_headers(
        &app,
        request("POST", "/api/auth/login", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["authenticated"], true);
    assert!(
        body["expires_at"].is_number(),
        "login must report the session expiry"
    );
    assert_eq!(
        headers
            .get("cache-control")
            .and_then(|value| value.to_str().ok()),
        Some("no-store"),
        "a session grant must never sit in a proxy cache"
    );
    let cookie = set_cookie(&headers);
    assert!(cookie.starts_with("hl-session="));
    assert!(
        cookie.contains("HttpOnly"),
        "scripts must not read the session"
    );
    assert!(
        cookie.contains("SameSite=Strict"),
        "cross-site sends must be blocked"
    );
    assert!(cookie.contains("Path=/"));
    assert!(
        cookie.contains("Max-Age="),
        "the cookie must expire with the session"
    );
    assert!(
        !cookie.contains("Secure"),
        "a plain HTTP login must not demand HTTPS"
    );
    Ok(())
}

#[tokio::test]
async fn https_login_marks_the_cookie_secure() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, _, headers) = call_headers(
        &app,
        request_with_headers(
            "POST",
            "/api/auth/login",
            &[
                ("authorization", "Bearer test-token".to_owned()),
                ("x-forwarded-proto", "https".to_owned()),
            ],
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert!(
        set_cookie(&headers).contains("Secure"),
        "an HTTPS login must withhold the cookie on plain HTTP hops"
    );
    Ok(())
}

#[tokio::test]
async fn login_never_echoes_the_bearer_token() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (status, body, headers) = call_headers(
        &app,
        request("POST", "/api/auth/login", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert!(
        !body.to_string().contains("test-token"),
        "the login body must not repeat the bearer token"
    );
    let cookie = set_cookie(&headers);
    assert!(
        !cookie.contains("test-token"),
        "the cookie must carry an opaque token, never the bearer"
    );
    let token = session_token(&cookie);
    assert_eq!(token.len(), SESSION_TOKEN_LEN);
    assert!(
        token.chars().all(|character| character.is_ascii_hexdigit()),
        "the session token must be opaque hex"
    );
    let (status, body, _) = call_headers(
        &app,
        request_with_headers(
            "GET",
            "/api/auth/session",
            &[("cookie", cookie_header(&token))],
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert!(!body.to_string().contains("test-token"));
    assert!(!body.to_string().contains(&token));
    Ok(())
}

#[tokio::test]
async fn session_endpoint_reports_expiry_per_credential() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (_, _, login_headers) = call_headers(
        &app,
        request("POST", "/api/auth/login", Some("test-token"), None)?,
    )
    .await?;
    let cookie = cookie_header(&session_token(&set_cookie(&login_headers)));
    let (status, body, _) = call_headers(
        &app,
        request_with_headers("GET", "/api/auth/session", &[("cookie", cookie)])?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["authenticated"], true);
    assert!(body["expires_at"].is_number());
    let (status, body, _) = call_headers(
        &app,
        request("GET", "/api/auth/session", Some("test-token"), None)?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["authenticated"], true);
    assert!(body["expires_at"].is_null(), "a bearer token has no expiry");
    Ok(())
}

#[tokio::test]
async fn session_cookie_is_read_across_multiple_cookie_headers() -> Result<()> {
    let env = TestEnv::new()?;
    let app = app(context(&env, Arc::new(ImageDeployer::default()))?);
    let (_, _, login_headers) = call_headers(
        &app,
        request("POST", "/api/auth/login", Some("test-token"), None)?,
    )
    .await?;
    let cookie = cookie_header(&session_token(&set_cookie(&login_headers)));
    let (status, body, _) = call_headers(
        &app,
        request_with_headers(
            "GET",
            "/api/auth/session",
            &[
                ("cookie", "CF_Authorization=foo".to_owned()),
                ("cookie", cookie),
            ],
        )?,
    )
    .await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["authenticated"], true);
    Ok(())
}
