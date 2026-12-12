//! TOTP-approved per-stack snapshot listing and restore endpoints.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, WebState, verify_totp};

#[derive(Debug, Deserialize)]
pub(super) struct RestoreRequest {
    code: String,
    #[serde(default)]
    snapshot: Option<String>,
}

pub(super) async fn snapshots(
    State(state): State<Arc<WebState>>,
    RoutePath(stack): RoutePath<String>,
) -> Result<Json<Value>, ApiError> {
    let snapshots = state
        .context
        .list_stack_snapshots(&stack)
        .await
        .map_err(ApiError::from)?;
    Ok(Json(json!({ "stack": stack, "snapshots": snapshots })))
}

pub(super) async fn apply(
    State(state): State<Arc<WebState>>,
    RoutePath(stack): RoutePath<String>,
    headers: HeaderMap,
    Json(body): Json<RestoreRequest>,
) -> Result<Json<Value>, ApiError> {
    let actor = headers
        .get("x-homelab-actor")
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("web")
        .to_owned();

    verify_totp(&state, &body.code).await?;
    let outcome = state
        .context
        .restore_stack(&stack, body.snapshot.as_deref(), &actor)
        .await
        .map_err(ApiError::from)?;
    Ok(Json(json!({
        "stack": outcome.stack,
        "snapshot": outcome.snapshot,
        "safety_snapshot": outcome.safety_tag,
        "actor": actor,
        "image": outcome.record.image,
        "restored": true,
    })))
}
