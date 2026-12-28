//! Manual apply endpoint: queue one stack or every configured stack.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use hl_core::Manifest;
use serde::Deserialize;
use serde_json::json;

use super::{ApiError, WebState, actor_header};

mod events;
mod jobs;
mod render;
mod run;

pub(crate) use events::job_events;
pub(crate) use jobs::ApplyJobManager;

/// Body of `POST /api/apply`. An empty or missing `stack` applies every stack.
#[derive(Debug, Deserialize, Default)]
pub(super) struct ApplyRequest {
    #[serde(default)]
    stack: Option<String>,
    #[serde(default)]
    no_start: bool,
}

pub(super) async fn apply(
    State(state): State<Arc<WebState>>,
    headers: HeaderMap,
    Json(body): Json<ApplyRequest>,
) -> Result<Response, ApiError> {
    let actor = actor_header(&headers);
    let manifest = state.context.manifest_snapshot().await;
    let names = selected_stacks(&manifest, body.stack.as_deref())?;
    let stacks_label = names.join(", ");
    let started = match state
        .apply_jobs
        .start(format!("apply queued for stack(s): {stacks_label}"))
        .await
    {
        Ok(job) => job,
        Err(active) => return Ok(conflict_response(&active)),
    };
    let job_id = started.id;
    let state_for_job = Arc::clone(&state);
    let cleanup_state = Arc::clone(&state);
    let spawn_job_id = job_id.clone();
    let cleanup_job_id = job_id.clone();
    let no_start = body.no_start;
    tokio::spawn(async move {
        let execution = tokio::spawn(run::execute(
            state_for_job,
            spawn_job_id,
            actor,
            manifest,
            names,
            no_start,
        ));
        if let Err(error) = execution.await {
            let detail = format!("apply task terminated unexpectedly: {error}");
            tracing::error!(job_id = %cleanup_job_id, %error, "apply task panicked");
            cleanup_state
                .apply_jobs
                .fail(&cleanup_job_id, detail.clone(), detail, None)
                .await;
        }
    });
    let events_url = format!("/api/apply/jobs/{job_id}/events");
    Ok((
        StatusCode::ACCEPTED,
        Json(json!({
            "job_id": job_id,
            "status": "queued",
            "events_url": events_url,
        })),
    )
        .into_response())
}

fn conflict_response(active: &jobs::ActiveApply) -> Response {
    let detail = format!("apply job '{}' is already in progress", active.job_id);
    (
        StatusCode::CONFLICT,
        Json(json!({
            "error": detail.clone(),
            "code": "apply_in_progress",
            "field": null,
            "title": "Apply already in progress",
            "detail": detail,
            "remediation": "Wait for the active apply job to finish before starting another.",
            "active_job_id": active.job_id,
            "active_status": active.status.as_str(),
        })),
    )
        .into_response()
}

fn selected_stacks(manifest: &Manifest, requested: Option<&str>) -> Result<Vec<String>, ApiError> {
    match requested {
        Some(name) => {
            hl_core::validation::validate_stack_name(name)
                .map_err(|error| ApiError::validation("stack", error.to_string()))?;
            if !manifest.stacks.contains_key(name) {
                return Err(ApiError::not_found(format!(
                    "stack '{name}' is not configured"
                )));
            }
            Ok(vec![name.to_owned()])
        }
        None => {
            let names: Vec<String> = manifest.stacks.keys().cloned().collect();
            if names.is_empty() {
                return Err(ApiError::bad_request("no stacks are configured"));
            }
            Ok(names)
        }
    }
}
