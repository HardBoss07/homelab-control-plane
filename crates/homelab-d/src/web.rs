//! Tailscale-bound operator console: JSON wizard, routes, logs, and rollback.

mod api_error;
mod apply;
mod auth;
mod auth_state;
mod backup;
mod csrf;
mod doctor;
mod health;
mod journal;
mod lifecycle;
mod logs;
mod plan;
mod presets;
mod query;
mod redact;
mod restore;
mod rollback;
mod router;
mod routes;
mod secrets;
mod session_cookie;
pub mod session_store;
pub mod sessions;
mod stacks;
mod status;
mod structured;
mod update;
mod wizard;

pub(crate) use api_error::ApiError;
pub use health::loopback_router as health_router;
pub use router::build as router;
pub use structured::structured_errors;

use std::sync::Arc;

use axum::Json;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use hl_core::{PathLayout, WEB_API_TOKEN_KEY};
use hl_secrets::TotpGuard;
use subtle::ConstantTimeEq;
use tokio::sync::Mutex;
use zeroize::Zeroizing;

use crate::context::DaemonContext;
use crate::error::DaemonError;
use auth_state::{AuthDecision, AuthFailureStore};

/// Failed bearer attempts allowed before a temporary cooldown.
pub const AUTH_MAX_FAILURES: u32 = 5;
/// Cooldown duration after repeated failures, in seconds.
pub const AUTH_COOLDOWN_SECS: u64 = 60;
/// Fixed delay applied to every failed bearer attempt, in milliseconds.
pub const AUTH_FAILURE_DELAY_MS: u64 = 250;

/// Shared authentication, daemon context, and in-memory wizard sessions.
pub struct WebState {
    pub(crate) context: Arc<DaemonContext>,
    token: Zeroizing<String>,
    pub(crate) wizards: Mutex<sessions::WizardSessions>,
    pub(crate) totp_seeds: Mutex<sessions::TotpSeeds>,
    pub(crate) admin_secrets: Mutex<sessions::AdminSecrets>,
    pub(crate) totp_guard: TotpGuard,
    pub(crate) vault_lock: Mutex<()>,
    auth_failures: AuthFailureStore,
    /// Bounded in-memory store of opaque cookie session tokens.
    pub(crate) auth_sessions: Mutex<session_store::SessionStore>,
}

impl std::fmt::Debug for WebState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WebState")
            .field("context", &self.context)
            .field("token_configured", &!self.token.is_empty())
            .finish_non_exhaustive()
    }
}

impl WebState {
    /// Builds state with a token from `HOMELAB_WEB_TOKEN` or the decrypted vault.
    #[must_use]
    pub fn new(context: Arc<DaemonContext>) -> Self {
        let token = std::env::var("HOMELAB_WEB_TOKEN")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                context
                    .admin_secret(WEB_API_TOKEN_KEY)
                    .ok()
                    .flatten()
                    .map(|value| value.as_str().to_owned())
            })
            .unwrap_or_default();
        Self::with_token(context, token)
    }

    /// Builds state with an explicit bearer token.
    #[must_use]
    pub fn with_token(context: Arc<DaemonContext>, token: impl Into<String>) -> Self {
        let totp_guard = TotpGuard::load(context.layout());
        let auth_failures = AuthFailureStore::load(context.layout());
        Self {
            context,
            token: Zeroizing::new(token.into()),
            wizards: Mutex::new(sessions::WizardSessions::default()),
            totp_seeds: Mutex::new(sessions::TotpSeeds::default()),
            admin_secrets: Mutex::new(sessions::AdminSecrets::default()),
            totp_guard,
            vault_lock: Mutex::new(()),
            auth_failures,
            auth_sessions: Mutex::new(session_store::SessionStore::default()),
        }
    }

    /// Returns true when a bearer token was configured.
    #[must_use]
    pub fn token_configured(&self) -> bool {
        !self.token.is_empty()
    }

    /// Returns the daemon context shared by every console listener.
    #[must_use]
    pub fn context(&self) -> &DaemonContext {
        &self.context
    }

    /// Returns the control plane layout.
    pub(crate) fn layout(&self) -> &PathLayout {
        self.context.layout()
    }

    /// Returns the in-memory session store.
    ///
    /// Exposed so integration tests can seed sessions with controlled
    /// timestamps; runtime code only reaches the store through the router.
    #[must_use]
    pub fn auth_sessions(&self) -> &Mutex<session_store::SessionStore> {
        &self.auth_sessions
    }
}

async fn os_updates() -> Json<crate::health::OsUpdateStatus> {
    Json(crate::health::os_update_status())
}

async fn authorize(State(state): State<Arc<WebState>>, request: Request, next: Next) -> Response {
    let now = crate::clock::now_unix();
    let expected = state.token.as_bytes();
    let provided = bearer(&request);
    let bearer_ok = match provided {
        Some(value) if !expected.is_empty() => value.as_bytes().ct_eq(expected).into(),
        _ => false,
    };
    let cookie_ok = match session_cookie::session_cookie_token(request.headers()) {
        Some(token) => {
            let mut sessions = state.auth_sessions.lock().await;
            sessions.lookup(&token, now).is_some()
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
        AuthDecision::Allowed => next.run(request).await,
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

fn bearer(request: &Request) -> Option<String> {
    request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(|value| value.trim().to_owned())
}

/// Reads the `X-Homelab-Actor` header, stripping control characters and
/// capping the result at 64 characters.
pub(crate) fn actor_header(headers: &HeaderMap) -> String {
    let cleaned: String = headers
        .get("x-homelab-actor")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("web")
        .chars()
        .filter(|character| !character.is_control())
        .take(64)
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() {
        "web".to_owned()
    } else {
        cleaned.to_owned()
    }
}

/// Verifies an operator TOTP code against the encrypted admin seed.
pub(crate) async fn verify_totp(state: &WebState, code: &str) -> Result<(), ApiError> {
    // Identity and seed loads do file reads plus age decryption, so they run
    // on a blocking pool instead of the async executor.
    let layout = state.layout().clone();
    let seed = tokio::task::spawn_blocking(move || {
        let identity = hl_secrets::load_identity(&layout)?;
        hl_secrets::load_totp(&layout, &identity)
    })
    .await
    .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?
    .map_err(|error| ApiError::from(DaemonError::Secrets(error)))?;
    let manifest = state.context.manifest_snapshot().await;
    state
        .totp_guard
        .verify(
            &seed,
            hl_secrets::canonical_totp_issuer(Some(&manifest.node.name)),
            hl_secrets::TOTP_ACCOUNT,
            code.trim(),
            crate::clock::now_unix(),
        )
        .map_err(|error| ApiError::forbidden(format!("TOTP verification failed: {error}")))
}
