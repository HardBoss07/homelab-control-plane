//! TOTP-approved operator rollback endpoint.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, WebState, verify_totp};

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
