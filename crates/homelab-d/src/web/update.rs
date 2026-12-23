//! TOTP-approved manual trigger for digest-pinned stack updates.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, WebState, actor_header, verify_totp};
use crate::error::DaemonError;

/// Update request carrying the current 6-digit TOTP code.
#[derive(Debug, Deserialize)]
pub(super) struct UpdateRequest {
    #[serde(default)]
    code: String,
}

pub(super) async fn apply(
    State(state): State<Arc<WebState>>,
    RoutePath(stack): RoutePath<String>,
    headers: HeaderMap,
    Json(body): Json<UpdateRequest>,
) -> Result<Json<Value>, ApiError> {
    // Validate the stack name and update target before verifying TOTP so a
    // malformed request never burns a verification window.
    hl_core::validation::validate_stack_name(&stack)
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    state
        .context
        .validate_update_target(&stack)
        .await
        .map_err(|error| match error {
            DaemonError::UnknownStack(_) => ApiError::not_found(error.to_string()),
            other => ApiError::from(other),
        })?;
    let code = body.code.trim();
    if code.is_empty() {
        return Err(ApiError::validation(
            "code",
            "a current 6-digit TOTP code is required",
        ));
    }
    verify_totp(&state, code).await?;

    let actor = actor_header(&headers);
    let outcome =
        state
            .context
            .update_stack(&stack, &actor)
            .await
            .map_err(|error| match error {
                DaemonError::UnknownStack(_) => ApiError::not_found(error.to_string()),
                other => ApiError::from(other),
            })?;
    Ok(Json(json!({
        "stack": outcome.stack,
        "actor": actor,
        "previous_digest": outcome.previous_digest,
        "digest": outcome.digest,
        "changed": outcome.changed,
        "rolled_back": outcome.rolled_back,
    })))
}
