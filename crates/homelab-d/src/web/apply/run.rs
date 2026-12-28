//! Long-running apply execution and event journal lifecycle.

use std::sync::Arc;

use hl_core::{Manifest, PathLayout};
use hl_secrets::VaultData;
use serde_json::{Value, json};

use super::super::{ApiError, WebState};
use super::render;
use crate::audit::{AuditEvent, AuditKind};
use crate::error::DaemonError;
use crate::health::{HealthSummary, collect_health_summary};
use crate::state::TriggerSource;

pub(super) async fn execute(
    state: Arc<WebState>,
    job_id: String,
    actor: String,
    manifest: Arc<Manifest>,
    names: Vec<String>,
    no_start: bool,
) {
    let stacks_label = names.join(", ");
    let start_detail = format!("apply started for stack(s): {stacks_label}");
    state
        .apply_jobs
        .mark_running(&job_id, start_detail.clone())
        .await;
    append_journal(&state, &start_detail, &actor);

    match run_apply(&state, &actor, &manifest, &names, no_start).await {
        Ok(value) => {
            let complete = value
                .get("complete")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if complete {
                let detail = format!("apply completed for stack(s): {stacks_label}");
                append_journal(&state, &detail, &actor);
                state.apply_jobs.complete(&job_id, value, detail).await;
            } else {
                let failed = value
                    .get("failed")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len);
                let detail = format!("apply failed for {failed} stack(s): {stacks_label}");
                append_journal(&state, &detail, &actor);
                state
                    .apply_jobs
                    .fail(&job_id, detail.clone(), detail, Some(value))
                    .await;
            }
        }
        Err(error) => {
            let detail = format!("apply failed for stack(s): {stacks_label}");
            append_journal(&state, &detail, &actor);
            state
                .apply_jobs
                .fail(&job_id, error.message().to_owned(), detail, None)
                .await;
        }
    }
}

fn append_journal(state: &WebState, detail: &str, actor: &str) {
    if let Err(error) = state
        .context
        .audit()
        .append(&AuditEvent::new(AuditKind::Apply, None, detail).with_actor(actor))
    {
        tracing::error!(%error, "failed to record apply event");
    }
}

async fn run_apply(
    state: &Arc<WebState>,
    actor: &str,
    manifest: &Arc<Manifest>,
    names: &[String],
    no_start: bool,
) -> Result<Value, ApiError> {
    let layout = state.layout().clone();
    let mut rendered = Vec::new();
    let mut applied = Vec::new();
    let mut failures = Vec::new();
    if no_start {
        for name in names {
            let lock = state.context.stack_lock(name).await;
            let _stack_guard = lock.lock().await;
            let vault_guard = state.vault_lock.lock().await;
            let context = Arc::clone(&state.context);
            let render_layout = layout.clone();
            let render_manifest = Arc::clone(manifest);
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
        for name in names {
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

    let all_failed = !names.is_empty() && failures.len() == names.len();
    let (warnings, ingress_finalized) = if all_failed {
        (Vec::new(), false)
    } else {
        (
            finalize_ingress(state, &layout, manifest, names).await?,
            true,
        )
    };
    let health = if no_start || all_failed {
        HealthSummary::skipped()
    } else {
        collect_health_summary(names).await
    };

    if failures.is_empty() && applied.is_empty() && rendered.is_empty() {
        return Err(ApiError::bad_request("apply produced no results"));
    }
    Ok(json!({
        "applied": applied,
        "rendered": rendered,
        "failed": failures,
        "warnings": warnings,
        "health": health,
        "no_start": no_start,
        "ingress_finalized": ingress_finalized,
        "actor": actor,
        "complete": failures.is_empty(),
    }))
}

async fn finalize_ingress(
    state: &WebState,
    layout: &PathLayout,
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
