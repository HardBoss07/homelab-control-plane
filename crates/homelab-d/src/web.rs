//! Tailscale-bound operator console: JSON wizard, routes, logs, and rollback.

mod api_error;
mod apply;
mod auth;
mod auth_state;
mod backup;
mod csrf;
mod doctor;
mod guard;
mod health;
mod journal;
mod lifecycle;
mod logs;
mod plan;
mod presets;
mod query;
mod redact;
mod request_log;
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
#[doc(hidden)]
pub use api_error::{
    test_api_error_response, test_backup_error_response, test_wizard_error_response,
};
pub use health::loopback_router as health_router;
pub use request_log::{log_http_requests, mark_shutting_down};
pub use router::build as router;
pub use structured::structured_errors;

use std::sync::Arc;

use axum::Json;
use axum::http::HeaderMap;
use hl_core::{PathLayout, WEB_API_TOKEN_KEY};
use hl_secrets::TotpGuard;
use tokio::sync::Mutex;
use zeroize::Zeroizing;

use crate::context::DaemonContext;
use crate::error::DaemonError;
use auth_state::AuthFailureStore;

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
    pub(crate) vault_lock: Arc<Mutex<()>>,
    pub(crate) apply_jobs: Arc<apply::ApplyJobManager>,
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
            vault_lock: Arc::new(Mutex::new(())),
            apply_jobs: Arc::new(apply::ApplyJobManager::new()),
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

    /// Returns active wizard, pending TOTP seed, and admin secret counts.
    ///
    /// Exposed so integration tests can assert cleanup of sensitive maps.
    #[doc(hidden)]
    #[must_use]
    pub async fn session_secret_counts(&self) -> (usize, usize, usize) {
        (
            self.wizards.lock().await.len(),
            self.totp_seeds.lock().await.len(),
            self.admin_secrets.lock().await.len(),
        )
    }

    /// Seeds a pending TOTP seed and admin secret pair for a session id.
    ///
    /// Exposed so integration tests can assert cleanup of sensitive maps.
    #[doc(hidden)]
    pub async fn seed_session_secrets(&self, id: &str) {
        let now = crate::clock::now_unix();
        self.totp_seeds.lock().await.get_or_create(id, now);
        self.admin_secrets.lock().await.get_or_create(id, now);
    }

    /// Returns a clone of the vault lock handle for cancellation tests.
    #[doc(hidden)]
    #[must_use]
    pub fn vault_lock_handle(&self) -> Arc<Mutex<()>> {
        Arc::clone(&self.vault_lock)
    }
}

async fn os_updates() -> Json<crate::health::OsUpdateStatus> {
    Json(crate::health::os_update_status())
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
