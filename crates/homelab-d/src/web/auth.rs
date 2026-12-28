//! Session cookie lifecycle for the operator console.
//!
//! Login exchanges the configured bearer token for a hardened session cookie
//! so browser clients authenticate without keeping the token in script
//! visible storage. Logout revokes the server side session and tells the
//! browser to forget the cookie. Session reports the remaining lifetime so
//! the console UI can warn before a cookie dies. No response body or cookie
//! ever carries the bearer token: the cookie holds only the opaque session
//! token, and the bearer token is compared in constant time.

use std::sync::Arc;
use std::time::Duration;

use axum::Json;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use subtle::ConstantTimeEq;

use super::{
    AUTH_FAILURE_DELAY_MS, ApiError, WebState, actor_header, auth_state::AuthDecision, csrf,
    guard::bearer, session_cookie,
};
use crate::audit::{AuditEvent, AuditKind};
use crate::clock::now_unix;

/// Exchanges the configured bearer token for a hardened session cookie.
///
/// The credential arrives in the `Authorization` header, exactly like every
/// other console request. The response sets the session cookie and never
/// echoes the bearer token. Failed attempts share the same persistent
/// failure budget and cooldown as the guarded API.
pub(super) async fn login(State(state): State<Arc<WebState>>, request: Request) -> Response {
    // A cross site login could plant a session cookie in the victim's
    // browser, so the CSRF origin verdict guards the grant as well.
    if csrf::rejects_cookie_mutation(request.method(), request.headers()) {
        return ApiError::forbidden("cross-origin login request rejected").into_response();
    }
    let actor = actor_header(request.headers());
    let now = now_unix();
    let provided = bearer(&request);
    let expected = state.token.as_bytes();
    let token_ok = match provided {
        Some(value) if !expected.is_empty() => value.as_bytes().ct_eq(expected).into(),
        _ => false,
    };
    match state
        .auth_failures
        .record_attempt(token_ok, now, state.layout())
        .await
    {
        AuthDecision::TooManyRequests => {
            audit_auth(&state, &actor, "login failed: rate limited");
            ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "too many failed login attempts; retry later",
            )
            .into_response()
        }
        AuthDecision::Unauthorized => {
            // Pace every failure so brute force stays slow even when the
            // persisted state file is missing.
            tokio::time::sleep(Duration::from_millis(AUTH_FAILURE_DELAY_MS)).await;
            audit_auth(&state, &actor, "login failed: missing or invalid API token");
            ApiError::new(StatusCode::UNAUTHORIZED, "missing or invalid API token").into_response()
        }
        AuthDecision::Allowed => {
            let created = {
                let mut sessions = state.auth_sessions.lock().await;
                sessions.create(now)
            };
            let mut response = Json(json!({
                "authenticated": true,
                "expires_at": created.info.expires_at,
            }))
            .into_response();
            response.headers_mut().insert(
                header::SET_COOKIE,
                session_cookie::session_set_cookie(
                    created.token.as_str(),
                    created.info.expires_at.saturating_sub(now),
                    is_https(&request),
                ),
            );
            // A session grant must never sit in a proxy cache.
            response
                .headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            audit_auth(&state, &actor, "login succeeded");
            response
        }
    }
}

/// Reports the authenticated state and the session expiry, if the caller
/// authenticated with a cookie.
///
/// The route sits behind the shared `authorize` guard, so a response here
/// implies a valid credential. Bearer clients report `expires_at: null`
/// because a bearer token has no server side expiry; cookie clients learn
/// when their rolling idle window dies. The active lookup refreshes the idle
/// timer, matching the guard's behaviour on user-initiated requests.
pub(super) async fn session(State(state): State<Arc<WebState>>, request: Request) -> Json<Value> {
    let now = now_unix();
    let expires_at = match session_cookie::session_cookie_token(request.headers()) {
        Some(token) => {
            let mut sessions = state.auth_sessions.lock().await;
            sessions.lookup(&token, now).map(|info| info.expires_at)
        }
        None => None,
    };
    Json(json!({
        "authenticated": true,
        "expires_at": expires_at,
    }))
}

/// Revokes the session behind the caller's cookie and clears it in the
/// browser.
///
/// Logout is idempotent: a request without a live session still receives a
/// clearing cookie, so the browser forgets any stale value. The response
/// body carries no session material.
pub(super) async fn logout(State(state): State<Arc<WebState>>, request: Request) -> Response {
    if csrf::rejects_cookie_mutation(request.method(), request.headers()) {
        return ApiError::forbidden("cross-origin logout request rejected").into_response();
    }
    let actor = actor_header(request.headers());
    let now = now_unix();
    let revoked = match session_cookie::session_cookie_token(request.headers()) {
        Some(token) => {
            let mut sessions = state.auth_sessions.lock().await;
            sessions.sweep(now);
            sessions.delete(&token)
        }
        None => false,
    };
    let detail = if revoked {
        "logout revoked active session"
    } else {
        "logout with no active session"
    };
    audit_auth(&state, &actor, detail);
    let mut response = Json(json!({
        "logged_out": true,
        "revoked": revoked,
    }))
    .into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        session_cookie::session_clear_cookie(is_https(&request)),
    );
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// True when the reverse proxy signalled an HTTPS client connection.
///
/// Traefik terminates TLS and proxies plain HTTP to the daemon, so
/// `X-Forwarded-Proto` is the only signal a handler can use to decide
/// whether the `Secure` cookie flag applies.
pub(super) fn is_https(request: &Request) -> bool {
    request
        .headers()
        .get("x-forwarded-proto")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.trim().eq_ignore_ascii_case("https"))
}

fn audit_auth(state: &WebState, actor: &str, detail: &str) {
    let event = AuditEvent::new(AuditKind::Auth, None, detail).with_actor(actor);
    if let Err(error) = state.context.audit().append(&event) {
        tracing::error!(%error, "failed to persist auth journal event");
    }
}
