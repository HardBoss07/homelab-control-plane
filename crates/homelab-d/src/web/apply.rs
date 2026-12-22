//! Manual apply endpoint: deploy one stack or every configured stack.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, WebState, actor_header};
use crate::state::TriggerSource;

/// Body of `POST /api/apply`. An empty or missing `stack` applies every stack.
#[derive(Debug, Deserialize, Default)]
pub(super) struct ApplyRequest {
    #[serde(default)]
    stack: Option<String>,
}

pub(super) async fn apply(
    State(state): State<Arc<WebState>>,
    headers: HeaderMap,
    Json(body): Json<ApplyRequest>,
) -> Result<Json<Value>, ApiError> {
    let actor = actor_header(&headers);
    let manifest = state.context.manifest_snapshot().await;
    let names: Vec<String> = match &body.stack {
        Some(name) => {
            hl_core::validation::validate_stack_name(name)
                .map_err(|error| ApiError::validation("stack", error.to_string()))?;
            if !manifest.stacks.contains_key(name) {
                return Err(ApiError::not_found(format!(
                    "stack '{name}' is not configured"
                )));
            }
            vec![name.clone()]
        }
        None => manifest.stacks.keys().cloned().collect(),
    };
    if names.is_empty() {
        return Err(ApiError::bad_request("no stacks are configured"));
    }

    let mut applied = Vec::new();
    let mut failures = Vec::new();
    for name in names {
        match state
            .context
            .deploy_stack(&name, TriggerSource::Manual)
            .await
        {
            Ok(record) => applied.push(json!({
                "stack": name,
                "image": record.image,
                "digest": record.digest,
            })),
            Err(error) => failures.push(json!({
                "stack": name,
                "error": error.to_string(),
            })),
        }
    }
    if failures.is_empty() && applied.is_empty() {
        return Err(ApiError::bad_request("apply produced no results"));
    }
    Ok(Json(json!({
        "applied": applied,
        "failed": failures,
        "actor": actor,
        "complete": failures.is_empty(),
    })))
}
