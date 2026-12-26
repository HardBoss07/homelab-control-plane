//! Shared API guard for bearer tokens, session cookies, CSRF, failure
//! cooldown, and rolling session-activity sliding.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use subtle::ConstantTimeEq;

use super::{
    AUTH_FAILURE_DELAY_MS, ApiError, WebState, auth, auth_state::AuthDecision, csrf, session_cookie,
};

pub(super) async fn authorize(
    State(state): State<Arc<WebState>>,
    request: Request,
    next: Next,
) -> Response {
    let now = crate::clock::now_unix();
    let expected = state.token.as_bytes();
    let provided = bearer(&request);
    let bearer_ok = match provided {
        Some(value) if !expected.is_empty() => value.as_bytes().ct_eq(expected).into(),
        _ => false,
    };
    let passive = passive_request(request.headers());
    let https = auth::is_https(&request);
    let cookie_token = session_cookie::session_cookie_token(request.headers());
    let cookie_ok = match cookie_token.as_deref() {
        Some(token) => {
            let mut sessions = state.auth_sessions.lock().await;
            sessions.lookup_passive(token, now).is_some()
        }
        None => false,
    };
    let allowed = bearer_ok || cookie_ok;
    // Cookie-only mutations get the CSRF origin verdict; a valid bearer
    // header cannot ride along on a cross-site request, so it needs no check.
    if !bearer_ok && cookie_ok && csrf::rejects_cookie_mutation(request.method(), request.headers())
    {
        return ApiError::forbidden("cross-origin session request rejected").into_response();
    }
    // Neither credential logs its value: only the boolean verdict is kept.
    match state
        .auth_failures
        .record_attempt(allowed, now, state.layout())
        .await
    {
        AuthDecision::Allowed => {
            let refreshed_cookie = if !bearer_ok
                && cookie_ok
                && !passive
                && let Some(token) = cookie_token
            {
                let mut sessions = state.auth_sessions.lock().await;
                sessions
                    .lookup(&token, now)
                    .map(|info| (token, info.expires_at))
            } else {
                None
            };
            let mut response = next.run(request).await;
            if let Some((token, expires_at)) = refreshed_cookie
                && !response.headers().contains_key(header::SET_COOKIE)
            {
                response.headers_mut().insert(
                    header::SET_COOKIE,
                    session_cookie::session_set_cookie(
                        &token,
                        expires_at.saturating_sub(now),
                        https,
                    ),
                );
                if let Ok(value) = header::HeaderValue::from_str(&expires_at.to_string()) {
                    response
                        .headers_mut()
                        .insert("x-homelab-session-expires", value);
                }
            }
            response
        }
        AuthDecision::TooManyRequests => ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many failed authentication attempts; retry later",
        )
        .into_response(),
        AuthDecision::Unauthorized => {
            // Pace every failure so a missing state file still slows a brute-force attempt.
            tokio::time::sleep(std::time::Duration::from_millis(AUTH_FAILURE_DELAY_MS)).await;
            ApiError::new(StatusCode::UNAUTHORIZED, "missing or invalid API token").into_response()
        }
    }
}

/// True when the console marked the request as a passive background poll that
/// must not slide the session inactivity window.
fn passive_request(headers: &HeaderMap) -> bool {
    headers
        .get("x-homelab-passive")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes"
            )
        })
}

pub(super) fn bearer(request: &Request) -> Option<String> {
    request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(|value| value.trim().to_owned())
}
