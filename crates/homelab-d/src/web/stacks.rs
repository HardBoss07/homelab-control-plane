//! Stack inventory listing and TOTP-confirmed stack removal.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, WebState, actor_header, verify_totp};
use crate::audit::{AuditEvent, AuditKind};
use crate::error::DaemonError;

pub(super) async fn list(State(state): State<Arc<WebState>>) -> Result<Json<Value>, ApiError> {
    let manifest = state.context.manifest_snapshot().await;
    // Preset hooks come from the merged catalog so the console can explain
    // a null backup_hook and offer the preset hook instead of inventing
    // one. The manifest hook is the only value the backup runner executes.
    let presets_dir = state.layout().presets_dir();
    let catalog = tokio::task::spawn_blocking(move || hl_inspect::preset_catalog(&presets_dir))
        .await
        .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?
        .map_err(|error| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, error.to_string()))?;
    let status_layout = state.layout().clone();
    let status_stacks: Vec<(String, hl_core::StackConfig)> = manifest
        .stacks
        .iter()
        .map(|(name, config)| (name.clone(), config.clone()))
        .collect();
    let statuses = match tokio::task::spawn_blocking(move || {
        crate::health::collect_stack_states(&status_layout, &status_stacks)
    })
    .await
    {
        Ok(statuses) => statuses,
        Err(error) => {
            tracing::warn!(%error, "stack status inspection failed");
            std::collections::HashMap::new()
        }
    };
    let stacks: Vec<Value> = manifest
        .stacks
        .iter()
        .map(|(name, config)| {
            let hook = clean_hook(
                config
                    .backup
                    .as_ref()
                    .and_then(|backup| backup.pre_hook.as_deref()),
            );
            let preset_hook = clean_hook(
                config
                    .preset
                    .as_deref()
                    .and_then(|preset| catalog.iter().find(|entry| entry.name == preset))
                    .and_then(|entry| entry.backup_hook.as_deref()),
            );
            let hook_state = match (hook, preset_hook) {
                (Some(_), _) => "manifest",
                (None, Some(_)) => "preset",
                (None, None) => "none",
            };
            json!({
                "name": name,
                "source_type": config.source_type,
                "repo": config.repo,
                "branch": config.branch,
                "preset": config.preset,
                "image": config.image,
                "build_mode": config.build_mode,
                "auto_deploy": config.auto_deploy,
                "secret_keys": config.secrets,
                "route_count": config.routes.len(),
                "volume_count": config.volumes.len(),
                "backup_hook": hook,
                "preset_backup_hook": preset_hook,
                "backup_hook_state": hook_state,
                "update_mode": config.update.mode,
                "status": statuses.get(name).map_or("unknown", String::as_str),
            })
        })
        .collect();
    Ok(Json(json!({ "stacks": stacks })))
}

/// Trims one hook string and maps blank or whitespace-only values to None.
fn clean_hook(hook: Option<&str>) -> Option<&str> {
    hook.map(str::trim).filter(|hook| !hook.is_empty())
}

/// Body of `POST /api/stacks/{stack}/remove`.
#[derive(Debug, Deserialize)]
pub(super) struct RemoveRequest {
    /// Current operator TOTP code; removal is destructive.
    code: String,
    /// Must exactly match the stack name in the path.
    confirm: String,
}

pub(super) async fn remove(
    State(state): State<Arc<WebState>>,
    RoutePath(stack): RoutePath<String>,
    headers: HeaderMap,
    Json(body): Json<RemoveRequest>,
) -> Result<Json<Value>, ApiError> {
    hl_core::validation::validate_stack_name(&stack)
        .map_err(|error| ApiError::validation("stack", error.to_string()))?;
    if body.confirm != stack {
        return Err(ApiError::validation(
            "confirm",
            "confirm must exactly match the stack name in the path",
        ));
    }
    let manifest = state.context.manifest_snapshot().await;
    let config = manifest
        .stacks
        .get(&stack)
        .cloned()
        .ok_or_else(|| DaemonError::UnknownStack(stack.clone()))?;
    verify_totp(&state, &body.code).await?;

    // Re-read and validate the manifest without this stack before stopping
    // containers so a concurrent edit or invalid manifest aborts first.
    updated_manifest_without(&state, &stack).await?;

    // Stop containers first so a failed compose down never rewrites the manifest.
    let env_guard = super::lifecycle::materialize_env_guard(&state, &stack, &config).await?;
    let invocation = crate::deploy::resolve_invocation(state.layout(), &stack, &config);
    let stop_result = hl_docker::run_compose(&invocation, hl_docker::ComposeAction::Down).await;
    drop(env_guard);
    stop_result.map_err(ApiError::from)?;

    // The snapshot above predates the compose run, which can take minutes.
    // Re-read the manifest under the vault lock so a concurrent CLI or wizard
    // write that landed during the stop is not clobbered by this removal.
    // CLI writers do not take this lock, so the window shrinks to the
    // read-write interval instead of closing completely. The vault lock is
    // released before the ingress re-finalize below so this handler never
    // holds both locks across the write, which would invert the apply
    // endpoint's ingress-then-vault lock order and risk a deadlock.
    let updated = {
        let vault_guard = Arc::clone(&state.vault_lock).lock_owned().await;
        let updated = updated_manifest_without(&state, &stack).await?;
        let text = updated
            .to_toml_string()
            .map_err(|error| ApiError::from(DaemonError::Core(error)))?;
        let layout = state.layout().clone();
        let path = layout.manifest_path();
        let remove_stack = stack.clone();
        tokio::task::spawn_blocking(move || -> crate::error::DaemonResult<()> {
            let _guard = vault_guard;
            hl_core::atomic_write_str(&path, &text)?;
            hl_secrets::remove_stack_env(&layout, &remove_stack)?;
            Ok(())
        })
        .await
        .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?
        .map_err(ApiError::from)?;
        updated
    };

    // Re-derive the ingress desired state so the removed stack's routes are
    // dropped from Traefik and, when Cloudflare is configured, from the
    // remote tunnel, DNS, and Access state. Lock order matches the apply
    // endpoint: ingress lock first, then the vault lock.
    let layout = state.layout().clone();
    let context = Arc::clone(&state.context);
    let _ingress_guard = state.context.ingress_lock().lock().await;
    let vault_guard = Arc::clone(&state.vault_lock).lock_owned().await;
    let finalize_layout = layout.clone();
    let finalize_manifest = updated.clone();
    tokio::task::spawn_blocking(move || {
        let _guard = vault_guard;
        context.with_vault_value(|vault| -> crate::error::DaemonResult<()> {
            hl_ingress::finalize_core_ingress(&finalize_layout, &finalize_manifest, vault)?;
            Ok(())
        })?
    })
    .await
    .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?
    .map_err(ApiError::from)?;
    drop(_ingress_guard);
    // Publish the persisted removal before the remote sync reads the manifest
    // snapshot, otherwise it would re-apply the deleted stack's routes.
    state.context.refresh_manifest().await;

    // Remote sync is best-effort here: the removal already succeeded and is
    // audited below, and the scheduler reconcile loop repairs any drift on
    // its next pass.
    if let Ok(Some(runtime)) = state.context.cloudflare_snapshot(&updated)
        && let Err(error) =
            hl_ingress::sync_ingress(&layout, &updated, &runtime.tunnel_id, &runtime.client, true)
                .await
    {
        tracing::warn!(%error, "remote ingress sync failed after stack removal");
    }

    let actor = actor_header(&headers);
    state.context.audit().append(
        &AuditEvent::new(
            AuditKind::StackRemoved,
            Some(stack.clone()),
            format!("removed stack '{stack}' and stopped its containers"),
        )
        .with_actor(&actor),
    )?;
    Ok(Json(
        json!({ "stack": stack, "removed": true, "actor": actor }),
    ))
}

/// Refreshes the manifest and validates it with one stack removed.
async fn updated_manifest_without(
    state: &WebState,
    stack: &str,
) -> Result<hl_core::Manifest, ApiError> {
    state.context.refresh_manifest().await;
    let manifest = state.context.manifest_snapshot().await;
    let mut updated = (*manifest).clone();
    updated.stacks.remove(stack);
    updated
        .validate()
        .map_err(|error| ApiError::validation("stack", error.to_string()))?;
    Ok(updated)
}
