//! Tailscale-bound operator console: JSON wizard, routes, logs, and rollback.

mod auth_state;
mod health;
mod journal;
mod logs;
mod redact;
mod restore;
mod rollback;
mod router;
mod routes;
pub mod sessions;
mod status;
mod update;
mod wizard;

pub use health::loopback_router as health_router;
pub use router::build as router;

use std::sync::Arc;

use axum::Json;
use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use hl_core::{PathLayout, WEB_API_TOKEN_KEY};
use hl_secrets::TotpGuard;
use serde_json::json;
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
    pub(crate) totp_guard: TotpGuard,
    auth_failures: AuthFailureStore,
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
            totp_guard,
            auth_failures,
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
}

async fn os_updates() -> Json<crate::health::OsUpdateStatus> {
    Json(crate::health::os_update_status())
}

async fn authorize(State(state): State<Arc<WebState>>, request: Request, next: Next) -> Response {
    let now = crate::clock::now_unix();
    let expected = state.token.as_bytes();
    let provided = bearer(&request);
    let allowed = match provided {
        Some(value) if !expected.is_empty() => value.as_bytes().ct_eq(expected).into(),
        _ => false,
    };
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

/// Error body returned to the console with a stable JSON shape.
pub(crate) struct ApiError {
    status: StatusCode,
    message: String,
}

impl ApiError {
    pub(crate) fn new(status: StatusCode, message: impl Into<String>) -> Self {
        Self {
            status,
            message: message.into(),
        }
    }

    pub(crate) fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, message)
    }

    pub(crate) fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, message)
    }

    pub(crate) fn forbidden(message: impl Into<String>) -> Self {
        Self::new(StatusCode::FORBIDDEN, message)
    }
}

impl From<DaemonError> for ApiError {
    fn from(error: DaemonError) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
    }
}

impl From<hl_ipc::StorageError> for ApiError {
    fn from(error: hl_ipc::StorageError) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
    }
}

impl From<hl_wizard::WizardError> for ApiError {
    fn from(error: hl_wizard::WizardError) -> Self {
        Self::bad_request(error.to_string())
    }
}

impl From<hl_secrets::SecretsError> for ApiError {
    fn from(error: hl_secrets::SecretsError) -> Self {
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string())
    }
}

impl From<hl_ingress::IngressError> for ApiError {
    fn from(error: hl_ingress::IngressError) -> Self {
        Self::bad_request(error.to_string())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(json!({ "error": self.message }))).into_response()
    }
}
