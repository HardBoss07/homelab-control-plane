//! Axum router for `POST /webhooks/github`.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::json;

use super::payload::{GitHubPayload, WebhookEvent};
use super::verify_signature;
use crate::context::DaemonContext;
use crate::state::TriggerSource;

/// Builds the webhook router with shared daemon state.
pub fn router(context: Arc<DaemonContext>) -> Router {
    Router::new()
        .route("/webhooks/github", post(handle))
        .with_state(context)
}

async fn handle(
    State(context): State<Arc<DaemonContext>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let signature = headers
        .get(super::SIGNATURE_HEADER)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();

    if !verify_signature(context.webhook_secret(), &body, signature) {
        return error_response(StatusCode::UNAUTHORIZED, "invalid signature");
    }

    let delivery = headers
        .get(super::DELIVERY_HEADER)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let Some(delivery) = delivery else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "missing X-GitHub-Delivery header",
        );
    };
    if !context.record_delivery(delivery).await {
        return error_response(StatusCode::CONFLICT, "duplicate GitHub delivery");
    }

    let event = headers
        .get("x-github-event")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if event == "ping" {
        return (StatusCode::OK, Json(json!({ "pong": true }))).into_response();
    }

    let event_kind = match event {
        "" | "push" => WebhookEvent::Push,
        "package" | "registry_package" => WebhookEvent::Package,
        other => {
            return (
                StatusCode::OK,
                Json(json!({ "ignored": true, "event": other })),
            )
                .into_response();
        }
    };

    let payload: GitHubPayload = match serde_json::from_slice(&body) {
        Ok(payload) => payload,
        Err(error) => return error_response(StatusCode::BAD_REQUEST, &error.to_string()),
    };

    let stacks = context
        .matching_auto_deploy_stacks(&payload, event_kind)
        .await;
    let mut deployed = Vec::new();
    let mut failed = Vec::new();

    for stack in stacks {
        match context.deploy_stack(&stack, TriggerSource::Webhook).await {
            Ok(record) => deployed.push(json!({
                "stack": stack,
                "image": record.image,
                "digest": record.digest,
            })),
            Err(error) => failed.push(json!({
                "stack": stack,
                "error": error.to_string(),
            })),
        }
    }

    Json(json!({
        "deployed": deployed,
        "failed": failed,
    }))
    .into_response()
}

fn error_response(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}
