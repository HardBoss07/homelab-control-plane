//! Axum router for provider webhooks under `POST /webhooks/<provider>`.

use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::json;

use super::Provider;
use super::payload::{GitHubPayload, WebhookEvent};
use super::verify_hmac;
use crate::context::DaemonContext;
use crate::state::TriggerSource;

/// Builds the webhook router with shared daemon state.
pub fn router(context: Arc<DaemonContext>) -> Router {
    Router::new()
        .route("/webhooks/{provider}", post(handle))
        .with_state(context)
}

async fn handle(
    State(context): State<Arc<DaemonContext>>,
    UrlPath(name): UrlPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(provider) = Provider::from_path(&name) else {
        return error_response(StatusCode::NOT_FOUND, "unknown webhook provider");
    };
    let signature = header(&headers, provider.signature_header()).unwrap_or_default();
    let verify_context = Arc::clone(&context);
    let verify_body = body.clone();
    let verification = tokio::task::spawn_blocking(move || {
        verify_context.with_secret_bytes(provider.secret_keys(), |secret| {
            verify_hmac(
                secret,
                &verify_body,
                &signature,
                provider.signature_has_prefix(),
            )
        })
    })
    .await;
    let authorized = match verification {
        Ok(Ok(authorized)) => authorized,
        Ok(Err(error)) => {
            return error_response(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string());
        }
        Err(error) => {
            tracing::error!(%error, "webhook signature verification task failed");
            return error_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                "signature verification task failed",
            );
        }
    };
    if !authorized {
        return error_response(StatusCode::UNAUTHORIZED, "invalid signature");
    }

    let Some(delivery) = provider
        .delivery_headers()
        .iter()
        .find_map(|header_name| header(&headers, header_name))
    else {
        return error_response(StatusCode::BAD_REQUEST, "missing delivery id header");
    };
    if !context.record_delivery(&delivery).await {
        return error_response(StatusCode::CONFLICT, "duplicate webhook delivery");
    }

    let event = header(&headers, provider.event_header()).unwrap_or_default();
    if event == "ping" {
        return (StatusCode::OK, Json(json!({ "pong": true }))).into_response();
    }
    let event_kind = match (provider, event.as_str()) {
        (Provider::Registry, "") => WebhookEvent::Package,
        (_, "" | "push") => WebhookEvent::Push,
        (_, "package" | "registry_package" | "registry") => WebhookEvent::Package,
        (_, other) => {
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

fn header(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn error_response(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}
