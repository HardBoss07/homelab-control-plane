//! Scope resolution and vault lookups shared by the secret set/rotate handlers.

use axum::http::StatusCode;
use hl_core::Manifest;
use hl_secrets::VaultData;

use super::ApiError;

/// Where a secret lives: the global admin vault or one stack's scope.
#[derive(Clone)]
pub(super) enum Scope {
    Admin,
    Stack(String),
}

/// Maps the request scope onto the admin vault or one configured stack.
pub(super) fn resolve_scope(
    scope: &str,
    stack: Option<&str>,
    manifest: &Manifest,
) -> Result<Scope, ApiError> {
    match scope {
        "admin" => Ok(Scope::Admin),
        "stack" => {
            let name = stack.unwrap_or("");
            if name.is_empty() {
                return Err(ApiError::validation(
                    "stack",
                    "stack scope requires a stack name",
                ));
            }
            hl_core::validation::validate_stack_name(name)
                .map_err(|error| ApiError::validation("stack", error.to_string()))?;
            if !manifest.stacks.contains_key(name) {
                return Err(ApiError::structured(
                    StatusCode::NOT_FOUND,
                    "unknown_stack",
                    Some("stack"),
                    format!("stack '{name}' is not configured"),
                ));
            }
            Ok(Scope::Stack(name.to_owned()))
        }
        other => Err(ApiError::validation(
            "scope",
            format!("'{other}' must be 'admin' or 'stack'"),
        )),
    }
}

/// Reports whether the key already exists in the selected scope.
pub(super) fn exists(vault: &VaultData, scope: &Scope, key: &str) -> bool {
    match scope {
        Scope::Admin => vault.admin.contains_key(key),
        Scope::Stack(name) => vault
            .stack_values(name)
            .is_some_and(|values| values.contains_key(key)),
    }
}

/// Stable scope name for the JSON response.
pub(super) fn kind(scope: &Scope) -> &'static str {
    match scope {
        Scope::Admin => "admin",
        Scope::Stack(_) => "stack",
    }
}

/// The stack name for stack scope, or `null` for admin scope.
pub(super) fn stack(scope: &Scope) -> Option<&str> {
    match scope {
        Scope::Admin => None,
        Scope::Stack(name) => Some(name.as_str()),
    }
}

/// Human-readable scope label for the audit journal.
pub(super) fn label(scope: &Scope) -> String {
    match scope {
        Scope::Admin => "admin scope".to_owned(),
        Scope::Stack(name) => format!("stack '{name}' scope"),
    }
}
