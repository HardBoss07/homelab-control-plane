//! Tailscale-bound operator console: JSON wizard, routes, logs, and rollback.

mod inspect;
mod journal;
mod logs;
mod redact;
mod restore;
mod rollback;
mod routes;
pub mod sessions;
mod status;
mod update;
mod wizard;

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use hl_core::PathLayout;
use hl_secrets::TotpGuard;
use serde_json::json;
use subtle::ConstantTimeEq;
use tokio::sync::Mutex;
use zeroize::Zeroizing;

use crate::context::DaemonContext;
use crate::error::DaemonError;

/// Failed bearer attempts allowed before a temporary cooldown.
pub const AUTH_MAX_FAILURES: u32 = 5;
/// Cooldown duration after repeated failures, in seconds.
pub const AUTH_COOLDOWN_SECS: u64 = 60;

#[derive(Debug, Default)]
struct AuthFailures {
    failures: u32,
    locked_until: u64,
}

/// Shared authentication, daemon context, and in-memory wizard sessions.
pub struct WebState {
    pub(crate) context: Arc<DaemonContext>,
    token: Zeroizing<String>,
    pub(crate) wizards: Mutex<sessions::WizardSessions>,
    pub(crate) totp_seeds: Mutex<sessions::TotpSeeds>,
    pub(crate) totp_guard: TotpGuard,
    auth_failures: Mutex<AuthFailures>,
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
                    .admin_secret("WEB_API_TOKEN")
                    .ok()
                    .flatten()
                    .or_else(|| context.admin_secret("web_api_token").ok().flatten())
                    .map(|value| value.as_str().to_owned())
            })
            .unwrap_or_default();
        Self::with_token(context, token)
    }

    /// Builds state with an explicit bearer token.
    #[must_use]
    pub fn with_token(context: Arc<DaemonContext>, token: impl Into<String>) -> Self {
        let totp_guard = TotpGuard::load(context.layout());
        Self {
            context,
            token: Zeroizing::new(token.into()),
            wizards: Mutex::new(sessions::WizardSessions::default()),
            totp_seeds: Mutex::new(sessions::TotpSeeds::default()),
            totp_guard,
            auth_failures: Mutex::new(AuthFailures::default()),
        }
    }

    /// Returns true when a bearer token was configured.
    #[must_use]
    pub fn token_configured(&self) -> bool {
        !self.token.is_empty()
    }

    /// Returns the control plane layout.
    pub(crate) fn layout(&self) -> &PathLayout {
        self.context.layout()
    }
}

/// Builds the console router. Every `/api` route requires the bearer token.
pub fn router(state: Arc<WebState>) -> Router {
    let api = Router::new()
        .route("/api/wizard", post(wizard::start))
        .route("/api/wizard/{id}", get(wizard::inspect_session))
        .route("/api/wizard/{flow}/step", post(wizard::submit))
        .route("/api/wizard/{id}/commit", post(wizard::commit))
        .route("/api/wizard/{id}/abort", post(wizard::abort))
        .route("/api/routes", get(routes::list))
        .route("/api/logs", get(logs::snapshot))
        .route("/api/logs/stream", get(logs::stream))
        .route("/api/journal", get(journal::list))
        .route("/api/os-updates", get(os_updates))
        .route("/api/status", get(status::get))
        .route("/api/snapshots/{stack}", get(restore::snapshots))
        .route("/api/restore/{stack}", post(restore::apply))
        .route("/api/rollback/{stack}", post(rollback::apply))
        .route("/api/update/{stack}", post(update::apply))
        .layer(middleware::from_fn_with_state(state.clone(), authorize))
        .with_state(state);
    api.merge(hl_web::router())
}

async fn os_updates() -> Json<crate::health::OsUpdateStatus> {
    Json(crate::health::os_update_status())
}

async fn authorize(State(state): State<Arc<WebState>>, request: Request, next: Next) -> Response {
    let now = crate::clock::now_unix();
    if now < state.auth_failures.lock().await.locked_until {
        return ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many failed authentication attempts; retry later",
        )
        .into_response();
    }

    let expected = state.token.as_bytes();
    let provided = bearer(&request);
    let allowed = match provided {
        Some(value) if !expected.is_empty() => value.as_bytes().ct_eq(expected).into(),
        _ => false,
    };
    let mut failures = state.auth_failures.lock().await;
    if allowed {
        failures.failures = 0;
        failures.locked_until = 0;
        drop(failures);
        next.run(request).await
    } else {
        failures.failures = failures.failures.saturating_add(1);
        if failures.failures >= AUTH_MAX_FAILURES {
            failures.failures = 0;
            failures.locked_until = now.saturating_add(AUTH_COOLDOWN_SECS);
        }
        ApiError::new(StatusCode::UNAUTHORIZED, "missing or invalid API token").into_response()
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
    let layout = state.layout();
    let identity = crate::identity::load_identity(layout).map_err(ApiError::from)?;
    let seed = hl_secrets::load_totp(layout, &identity).map_err(ApiError::from)?;
    let manifest = state.context.manifest_snapshot().await;
    state
        .totp_guard
        .verify(
            &seed,
            &manifest.node.name,
            "admin",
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
