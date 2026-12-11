//! Tailscale-bound operator console: JSON wizard, routes, logs, and rollback.

mod inspect;
mod logs;
mod redact;
mod rollback;
mod routes;
mod wizard;

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use hl_core::PathLayout;
use hl_wizard::WizardEngine;
use serde_json::json;
use subtle::ConstantTimeEq;
use tokio::sync::Mutex;
use zeroize::Zeroizing;

use crate::context::DaemonContext;
use crate::error::DaemonError;

/// Shared authentication, daemon context, and in-memory wizard sessions.
pub struct WebState {
    pub(crate) context: Arc<DaemonContext>,
    token: Zeroizing<String>,
    wizards: Mutex<HashMap<String, WizardEngine>>,
    totp_seeds: Mutex<HashMap<String, Vec<u8>>>,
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
                context.vault().and_then(|vault| {
                    vault
                        .admin_value("WEB_API_TOKEN")
                        .or_else(|| vault.admin_value("web_api_token"))
                })
            })
            .unwrap_or_default();
        Self::with_token(context, token)
    }

    /// Builds state with an explicit bearer token.
    #[must_use]
    pub fn with_token(context: Arc<DaemonContext>, token: impl Into<String>) -> Self {
        Self {
            context,
            token: Zeroizing::new(token.into()),
            wizards: Mutex::new(HashMap::new()),
            totp_seeds: Mutex::new(HashMap::new()),
        }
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
        .route("/api/wizard/{id}/input", post(wizard::submit))
        .route("/api/wizard/{id}/commit", post(wizard::commit))
        .route("/api/wizard/{id}/abort", post(wizard::abort))
        .route("/api/routes", get(routes::list))
        .route("/api/logs", get(logs::snapshot))
        .route("/api/logs/stream", get(logs::stream))
        .route("/api/rollback/{stack}", post(rollback::apply))
        .layer(middleware::from_fn_with_state(state.clone(), authorize))
        .with_state(state);
    api.merge(hl_web::router())
}

async fn authorize(State(state): State<Arc<WebState>>, request: Request, next: Next) -> Response {
    let expected = state.token.as_bytes();
    let provided = bearer(&request).or_else(|| query_token(&request));
    let allowed = match provided {
        Some(value) if !expected.is_empty() => value.as_bytes().ct_eq(expected).into(),
        _ => false,
    };
    if allowed {
        next.run(request).await
    } else {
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

fn query_token(request: &Request) -> Option<String> {
    request
        .uri()
        .query()
        .and_then(|query| {
            query
                .split('&')
                .find_map(|pair| pair.strip_prefix("token="))
        })
        .map(|value| value.trim().to_owned())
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
