//! Manual apply endpoint: deploy one stack or every configured stack.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::HeaderMap;
use hl_core::Manifest;
use hl_secrets::VaultData;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, WebState, actor_header};
use crate::error::DaemonError;
use crate::health::{HealthSummary, collect_health_summary};
use crate::state::TriggerSource;

mod render;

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
) -> Result<Json<Value>, ApiError> {
    let actor = actor_header(&headers);
    let manifest = state.context.manifest_snapshot().await;
    let names = selected_stacks(&manifest, body.stack.as_deref())?;
    let layout = state.layout().clone();

    let mut rendered = Vec::new();
    let mut applied = Vec::new();
    let mut failures = Vec::new();
    if body.no_start {
        for name in &names {
            let lock = state.context.stack_lock(name).await;
            let _stack_guard = lock.lock().await;
            let vault_guard = state.vault_lock.lock().await;
            let context = Arc::clone(&state.context);
            let render_layout = layout.clone();
            let render_manifest = Arc::clone(&manifest);
            let render_name = name.clone();
            let rendered_stack = tokio::task::spawn_blocking(move || {
                context.with_vault_value(|vault| {
                    render::render_stack(&render_layout, &render_manifest, &render_name, vault)
                })?
            })
            .await
            .map_err(|error| DaemonError::Task(error.to_string()))?
            .map_err(ApiError::from)?;
            rendered.push(rendered_stack);
            drop(vault_guard);
        }
    } else {
        // deploy_stack materializes the scoped .env under its per-stack lock.
        // The console vault lock is not held across a compose run, matching
        // the lifecycle.rs invariant, and deploy_stack is shared with the
        // webhook, IPC, and scheduler paths that have no console lock.
        for name in &names {
            match state
                .context
                .deploy_stack(name, TriggerSource::Manual)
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
    }

    let warnings = finalize_ingress(&state, &layout, &manifest, &names).await?;
    let health = if body.no_start {
        HealthSummary::skipped()
    } else {
        collect_health_summary(&names).await
    };

    if failures.is_empty() && applied.is_empty() && rendered.is_empty() {
        return Err(ApiError::bad_request("apply produced no results"));
    }
    Ok(Json(json!({
        "applied": applied,
        "rendered": rendered,
        "failed": failures,
        "warnings": warnings,
        "health": health,
        "no_start": body.no_start,
        "ingress_finalized": true,
        "actor": actor,
        "complete": failures.is_empty(),
    })))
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

async fn finalize_ingress(
    state: &WebState,
    layout: &hl_core::PathLayout,
    manifest: &Arc<Manifest>,
    names: &[String],
) -> Result<Vec<String>, ApiError> {
    let _ingress_guard = state.context.ingress_lock().lock().await;
    // The vault lock covers the vault load and dynamic.yml rendering only,
    // matching the no_start render path and web/lifecycle.rs. It is never
    // held across a compose run.
    let vault_guard = state.vault_lock.lock().await;
    let context = Arc::clone(&state.context);
    let finalize_layout = layout.clone();
    let finalize_manifest = Arc::clone(manifest);
    let finalize_names = names.to_vec();
    let result = tokio::task::spawn_blocking(move || {
        context.with_vault_value(|vault| -> crate::error::DaemonResult<Vec<String>> {
            let warnings = missing_secret_warnings(&finalize_manifest, &finalize_names, vault);
            hl_ingress::finalize_core_ingress(&finalize_layout, &finalize_manifest, vault)?;
            Ok(warnings)
        })?
    })
    .await
    .map_err(|error| DaemonError::Task(error.to_string()))?
    .map_err(ApiError::from);
    drop(vault_guard);
    result
}

fn missing_secret_warnings(
    manifest: &Manifest,
    names: &[String],
    vault: &VaultData,
) -> Vec<String> {
    let mut warnings = Vec::new();
    for name in names {
        let Some(stack) = manifest.stacks.get(name) else {
            continue;
        };
        let available = vault.stack_values(name);
        let present = stack
            .secrets
            .iter()
            .filter(|key| available.is_some_and(|values| values.contains_key(key.as_str())))
            .count();
        if present != stack.secrets.len() {
            warnings.push(format!(
                "stack '{name}' is missing {} vault secret key(s)",
                stack.secrets.len() - present
            ));
        }
    }
    warnings
}
