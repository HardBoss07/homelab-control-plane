//! Operator secret management: key inventory, write-once set, TOTP-guarded rotate.
//!
//! Secret values never leave the vault through this module. Responses only
//! carry key names and presence, and request values are write-only.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use zeroize::Zeroizing;

use super::{ApiError, WebState, actor_header, verify_totp};
use crate::audit::{AuditEvent, AuditKind};
use crate::error::DaemonError;

mod scope;
use scope::{Scope, exists, kind, label, resolve_scope, stack};

/// Request body for `POST /api/secrets/set` and `POST /api/secrets/rotate`.
#[derive(Debug, Deserialize)]
pub(super) struct SecretRequest {
    scope: String,
    #[serde(default)]
    stack: Option<String>,
    key: String,
    #[serde(default)]
    value: Option<String>,
    #[serde(default)]
    totp: Option<String>,
}

pub(super) async fn list(State(state): State<Arc<WebState>>) -> Result<Json<Value>, ApiError> {
    let layout = state.layout().clone();
    let vault_guard = Arc::clone(&state.vault_lock).lock_owned().await;
    let inventory = tokio::task::spawn_blocking(move || {
        let _guard = vault_guard;
        hl_secrets::with_vault(&layout, |vault| {
            let admin = vault.admin.keys().cloned().collect::<Vec<_>>();
            let stacks = vault
                .stacks
                .iter()
                .map(|(name, values)| (name.clone(), values.keys().cloned().collect::<Vec<_>>()))
                .collect::<Vec<_>>();
            Ok((admin, stacks))
        })
    })
    .await
    .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?
    .map_err(ApiError::from)?;
    let (admin, stacks) = inventory;
    let stacks: Vec<Value> = stacks
        .into_iter()
        .map(|(name, keys)| json!({ "stack": name, "keys": keys }))
        .collect();
    Ok(Json(json!({ "admin": admin, "stacks": stacks })))
}

/// Resolves the request scope and, for admin scope only, verifies a fresh
/// TOTP code. Stack scope skips the second factor to match the hl-cli secret
/// commands.
///
/// Callers validate the key, and the value for set, before calling this so a
/// malformed request is rejected without burning a TOTP window.
async fn resolve_scope_and_gate_admin(
    state: &WebState,
    scope: &str,
    stack: Option<&str>,
    totp: Option<&str>,
) -> Result<Scope, ApiError> {
    let manifest = state.context.manifest_snapshot().await;
    let resolved = resolve_scope(scope, stack, &manifest)?;
    if matches!(resolved, Scope::Admin) {
        let code = totp
            .map(str::trim)
            .filter(|code| !code.is_empty())
            .ok_or_else(|| {
                ApiError::validation("totp", "a 6-digit TOTP code is required for admin scope")
            })?;
        verify_totp(state, code).await?;
    }
    Ok(resolved)
}

pub(super) async fn set(
    State(state): State<Arc<WebState>>,
    headers: HeaderMap,
    Json(body): Json<SecretRequest>,
) -> Result<Json<Value>, ApiError> {
    let key = body.key.trim().to_owned();
    if !hl_core::validation::is_valid_env_key(&key) {
        return Err(ApiError::validation(
            "key",
            format!("secret key '{key}' must match [A-Za-z_][A-Za-z0-9_]*"),
        ));
    }
    let value = match body.value {
        Some(value) if !value.trim().is_empty() => Zeroizing::new(value),
        _ => {
            return Err(ApiError::validation(
                "value",
                "a non-empty value is required",
            ));
        }
    };
    let scope = resolve_scope_and_gate_admin(
        &state,
        &body.scope,
        body.stack.as_deref(),
        body.totp.as_deref(),
    )
    .await?;

    let layout = state.layout().clone();
    let vault_guard = Arc::clone(&state.vault_lock).lock_owned().await;
    let stored = tokio::task::spawn_blocking({
        let scope = scope.clone();
        let key = key.clone();
        move || -> Result<bool, DaemonError> {
            let _guard = vault_guard;
            let identity = hl_secrets::load_identity(&layout)?;
            let mut vault = hl_secrets::load_vault(&layout, &identity)?;
            if exists(&vault, &scope, &key) {
                return Ok(false);
            }
            match &scope {
                Scope::Admin => vault.set_admin(key.clone(), value.as_str()),
                Scope::Stack(name) => {
                    vault.set_stack_secret(name.clone(), key.clone(), value.as_str())
                }
            }
            hl_secrets::save_vault(&layout, &identity, &vault)?;
            Ok(true)
        }
    })
    .await
    .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?
    .map_err(ApiError::from)?;
    if !stored {
        return Err(ApiError::structured(
            StatusCode::CONFLICT,
            "key_exists",
            Some("key"),
            format!("secret key '{key}' already exists; rotate it instead of overwriting"),
        ));
    }

    let actor = actor_header(&headers);
    state.context.audit().append(
        &AuditEvent::new(
            AuditKind::SecretChanged,
            Some(label(&scope)),
            format!("stored secret key '{key}'; the value was not logged"),
        )
        .with_actor(&actor),
    )?;
    Ok(Json(json!({
        "stored": true,
        "scope": kind(&scope),
        "stack": stack(&scope),
        "key": key,
        "actor": actor,
    })))
}

pub(super) async fn rotate(
    State(state): State<Arc<WebState>>,
    headers: HeaderMap,
    Json(body): Json<SecretRequest>,
) -> Result<Json<Value>, ApiError> {
    let key = body.key.trim().to_owned();
    if !hl_core::validation::is_valid_env_key(&key) {
        return Err(ApiError::validation(
            "key",
            format!("secret key '{key}' must match [A-Za-z_][A-Za-z0-9_]*"),
        ));
    }
    let scope = resolve_scope_and_gate_admin(
        &state,
        &body.scope,
        body.stack.as_deref(),
        body.totp.as_deref(),
    )
    .await?;

    let layout = state.layout().clone();
    let vault_guard = Arc::clone(&state.vault_lock).lock_owned().await;
    let rotated = tokio::task::spawn_blocking({
        let scope = scope.clone();
        let key = key.clone();
        move || -> Result<bool, DaemonError> {
            let _guard = vault_guard;
            let identity = hl_secrets::load_identity(&layout)?;
            let mut vault = hl_secrets::load_vault(&layout, &identity)?;
            if !exists(&vault, &scope, &key) {
                return Ok(false);
            }
            let generated = hl_wizard::generate_secret(32);
            match &scope {
                Scope::Admin => vault.set_admin(key.clone(), generated.as_str()),
                Scope::Stack(name) => {
                    vault.set_stack_secret(name.clone(), key.clone(), generated.as_str())
                }
            }
            hl_secrets::save_vault(&layout, &identity, &vault)?;
            Ok(true)
        }
    })
    .await
    .map_err(|error| ApiError::from(DaemonError::Task(error.to_string())))?
    .map_err(ApiError::from)?;
    if !rotated {
        return Err(ApiError::structured(
            StatusCode::NOT_FOUND,
            "key_not_found",
            Some("key"),
            format!("secret key '{key}' does not exist; store it with set first"),
        ));
    }

    let actor = actor_header(&headers);
    state.context.audit().append(
        &AuditEvent::new(
            AuditKind::SecretChanged,
            Some(label(&scope)),
            format!(
                "rotated secret key '{key}'; restart or redeploy affected stacks to materialize the scoped .env"
            ),
        )
        .with_actor(&actor),
    )?;
    Ok(Json(json!({
        "rotated": true,
        "scope": kind(&scope),
        "stack": stack(&scope),
        "key": key,
        "actor": actor,
    })))
}
