//! Per-stack compose lifecycle actions exposed to the operator console.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use axum::http::HeaderMap;
use serde_json::{Value, json};

use super::{ApiError, WebState, actor_header};
use crate::audit::{AuditEvent, AuditKind};
use crate::error::DaemonError;

pub(super) async fn start(
    State(state): State<Arc<WebState>>,
    RoutePath(stack): RoutePath<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    lifecycle(state, stack, hl_docker::ComposeAction::Up, headers).await
}

pub(super) async fn stop(
    State(state): State<Arc<WebState>>,
    RoutePath(stack): RoutePath<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    lifecycle(state, stack, hl_docker::ComposeAction::Down, headers).await
}

pub(super) async fn restart(
    State(state): State<Arc<WebState>>,
    RoutePath(stack): RoutePath<String>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    lifecycle(state, stack, hl_docker::ComposeAction::Restart, headers).await
}

/// Runs one compose lifecycle action for one configured stack.
async fn lifecycle(
    state: Arc<WebState>,
    stack: String,
    action: hl_docker::ComposeAction,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    hl_core::validation::validate_stack_name(&stack)
        .map_err(|error| ApiError::validation("stack", error.to_string()))?;
    let manifest = state.context.manifest_snapshot().await;
    let config = manifest
        .stacks
        .get(&stack)
        .cloned()
        .ok_or_else(|| DaemonError::UnknownStack(stack.clone()))?;
    let invocation = crate::deploy::resolve_invocation(state.layout(), &stack, &config);
    if matches!(
        action,
        hl_docker::ComposeAction::Up | hl_docker::ComposeAction::Restart
    ) {
        let layout = state.layout().clone();
        let ensure_invocation = invocation.clone();
        tokio::task::spawn_blocking(move || {
            hl_docker::ensure_bind_mount_dirs(&layout, &ensure_invocation)
        })
        .await
        .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?
        .map_err(ApiError::from)?;
    }
    hl_docker::run_compose(&invocation, action)
        .await
        .map_err(ApiError::from)?;

    let actor = actor_header(&headers);
    let label = match action {
        hl_docker::ComposeAction::Up => "started",
        hl_docker::ComposeAction::Down => "stopped",
        hl_docker::ComposeAction::Restart => "restarted",
        hl_docker::ComposeAction::Pull => "pulled",
        hl_docker::ComposeAction::Build => "built",
    };
    state.context.audit().append(
        &AuditEvent::new(
            AuditKind::StackLifecycle,
            Some(stack.clone()),
            format!("{label} stack '{stack}' via the operator console"),
        )
        .with_actor(&actor),
    )?;
    Ok(Json(json!({
        "stack": stack,
        "action": label,
        "applied": true,
        "actor": actor,
    })))
}
