//! Per-stack compose lifecycle actions exposed only through the operator console.
//!
//! Lifecycle start, stop, and restart are a web-only operator extension with no
//! hl-cli command. Start and restart materialize the stack scoped `.env`
//! through the daemon vault under the console vault lock and hold a
//! `StackEnvGuard` across the compose run so decrypted secrets are unlinked on
//! every exit path.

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
    let lock = state.context.stack_lock(&stack).await;
    let _stack_guard = lock.lock().await;
    let invocation = crate::deploy::resolve_invocation(state.layout(), &stack, &config);
    let needs_env = matches!(
        action,
        hl_docker::ComposeAction::Up
            | hl_docker::ComposeAction::Down
            | hl_docker::ComposeAction::Restart
    );
    if needs_env {
        let layout = state.layout().clone();
        let ensure_invocation = invocation.clone();
        tokio::task::spawn_blocking(move || {
            hl_docker::ensure_bind_mount_dirs(&layout, &ensure_invocation)
        })
        .await
        .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?
        .map_err(ApiError::from)?;
    }
    let env_guard = if needs_env {
        Some(materialize_env_guard(&state, &stack, &config).await?)
    } else {
        None
    };
    let result = hl_docker::run_compose(&invocation, action).await;
    drop(env_guard);
    result.map_err(ApiError::from)?;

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

/// Materializes scoped `.env` files and returns the cleanup guard.
///
/// The vault lock only covers vault loading and `.env` materialization. It is
/// moved into the blocking task as an owned guard, so cancellation cannot
/// release it early, and it is never held across the compose run.
pub(super) async fn materialize_env_guard(
    state: &WebState,
    stack: &str,
    config: &hl_core::StackConfig,
) -> Result<hl_secrets::StackEnvGuard, ApiError> {
    let vault_guard = Arc::clone(&state.vault_lock).lock_owned().await;
    let context = Arc::clone(&state.context);
    let env_stack_name = stack.to_owned();
    let env_stack = config.clone();
    let guard = tokio::task::spawn_blocking(move || {
        let _guard = vault_guard;
        context.materialize_guarded_env(&env_stack_name, &env_stack)
    })
    .await
    .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?
    .map_err(ApiError::from)?;
    Ok(guard)
}
