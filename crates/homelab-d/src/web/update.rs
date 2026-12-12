//! Authenticated manual trigger for digest-pinned stack updates.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use serde_json::{Value, json};

use super::{ApiError, WebState};
use crate::error::DaemonError;

pub(super) async fn apply(
    State(state): State<Arc<WebState>>,
    RoutePath(stack): RoutePath<String>,
) -> Result<Json<Value>, ApiError> {
    hl_core::validation::validate_stack_name(&stack)
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    let outcome = state
        .context
        .update_stack(&stack)
        .await
        .map_err(|error| match error {
            DaemonError::UnknownStack(_) => ApiError::not_found(error.to_string()),
            other => ApiError::from(other),
        })?;
    Ok(Json(json!({
        "stack": outcome.stack,
        "previous_digest": outcome.previous_digest,
        "digest": outcome.digest,
        "changed": outcome.changed,
        "rolled_back": outcome.rolled_back,
    })))
}
