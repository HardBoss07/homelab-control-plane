//! TOTP-approved operator rollback endpoint.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, WebState, actor_header, verify_totp};

/// Rollback request carrying the current 6-digit TOTP code and optional pin-only mode.
#[derive(Debug, Deserialize)]
pub(super) struct RollbackRequest {
    code: String,
    #[serde(default)]
    no_start: bool,
}

pub(super) async fn apply(
    State(state): State<Arc<WebState>>,
    RoutePath(stack): RoutePath<String>,
    headers: HeaderMap,
    Json(body): Json<RollbackRequest>,
) -> Result<Json<Value>, ApiError> {
    let actor = actor_header(&headers);
    let no_start = body.no_start;

    verify_totp(&state, &body.code).await?;
    let record = state
        .context
        .rollback_stack(&stack, &actor, no_start)
        .await
        .map_err(ApiError::from)?;
    Ok(Json(json!({
        "stack": stack,
        "actor": actor,
        "image": record.image,
        "digest": record.digest,
        "rollback": true,
        "no_start": no_start,
    })))
}
