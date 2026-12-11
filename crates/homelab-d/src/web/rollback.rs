//! TOTP-approved operator rollback endpoint.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, WebState};
use crate::clock::now_unix;

/// Rollback request carrying the current 6-digit TOTP code.
#[derive(Debug, Deserialize)]
pub(super) struct RollbackRequest {
    code: String,
}

pub(super) async fn apply(
    State(state): State<Arc<WebState>>,
    RoutePath(stack): RoutePath<String>,
    headers: HeaderMap,
    Json(body): Json<RollbackRequest>,
) -> Result<Json<Value>, ApiError> {
    let actor = headers
        .get("x-homelab-actor")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("web")
        .to_owned();

    verify_totp(&state, &body.code).await?;
    let record = state
        .context
        .rollback_stack(&stack, &actor)
        .await
        .map_err(ApiError::from)?;
    Ok(Json(json!({
        "stack": stack,
        "actor": actor,
        "image": record.image,
        "digest": record.digest,
        "rollback": true,
    })))
}

async fn verify_totp(state: &WebState, code: &str) -> Result<(), ApiError> {
    let layout = state.layout();
    let identity = crate::identity::load_identity(layout).map_err(ApiError::from)?;
    let seed = hl_secrets::load_totp(layout, &identity).map_err(ApiError::from)?;
    let manifest = state.context.manifest_snapshot().await;
    state
        .totp_guard
        .verify(&seed, &manifest.node.name, "admin", code.trim(), now_unix())
        .map_err(|error| ApiError::forbidden(format!("TOTP verification failed: {error}")))
}
