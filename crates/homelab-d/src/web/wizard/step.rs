//! Typed per-step wizard input. Replaces the untyped JSON event endpoint.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use hl_core::{DEFAULT_CF_ACCOUNT_ID_KEY, DEFAULT_CF_API_TOKEN_KEY, DEFAULT_CF_ZONE_ID_KEY};
use serde_json::Value;

use super::describe;
mod event;
mod input;
use crate::clock::now_unix;
use crate::context::DaemonContext;
use crate::web::{ApiError, WebState};
pub use input::{StepInput, StepRequest, TunnelMode};

/// Applies one typed step to a live session, verifying Cloudflare first.
pub(crate) async fn submit(
    State(state): State<Arc<WebState>>,
    RoutePath(flow): RoutePath<String>,
    Json(request): Json<StepRequest>,
) -> Result<Json<Value>, ApiError> {
    let expected = match flow.as_str() {
        "init" => "init-node",
        "add" => "add-stack",
        other => {
            return Err(ApiError::bad_request(format!(
                "unknown wizard flow '{other}', expected 'init' or 'add'"
            )));
        }
    };
    let needs_cloudflare = {
        // Phase 1: validate the flow and snapshot the session under the
        // lock, then release it. into_event may await network calls, so
        // the engine lock must not be held across those awaits.
        let session = {
            let mut guard = state.wizards.lock().await;
            let engine = guard
                .get_mut(&request.session_id, now_unix())
                .ok_or_else(|| ApiError::not_found(inactive_session(&request.session_id)))?;
            if engine.session().flow_label() != expected {
                return Err(ApiError::bad_request(
                    "wizard session belongs to another flow",
                ));
            }
            if matches!(request.input, StepInput::CloudflareCredentials { .. })
                && engine.session().current_step() != Some(hl_wizard::WizardStep::CloudflareSetup)
            {
                return Err(ApiError::bad_request(
                    "wizard session is not awaiting Cloudflare credentials",
                ));
            }
            engine.session().clone()
        };
        // Verify Cloudflare only after the session, flow, and current step
        // checks pass so invalid requests make no outbound API calls.
        if let StepInput::CloudflareCredentials { secrets } = &request.input {
            verify_cloudflare(&state.context, secrets).await?;
        }
        // Phase 2: build the event outside the lock.
        let (event, created_tunnel) = request.input.into_event(&state, &session).await?;
        // Phase 3: apply under a fresh lock. The engine validates the
        // pair and the Phase 1 snapshot rejects a session that changed
        // while the event was built; a miss drops its secret entries.
        let outcome = {
            let mut guard = state.wizards.lock().await;
            let Some(engine) = guard.get_mut(&request.session_id, now_unix()) else {
                state.totp_seeds.lock().await.remove(&request.session_id);
                state.admin_secrets.lock().await.remove(&request.session_id);
                let error = ApiError::not_found(inactive_session(&request.session_id));
                return Err(reject_orphaned(error, &created_tunnel));
            };
            if !session.snapshot_matches(engine.session()) {
                let error = ApiError::bad_request(format!(
                    "wizard session '{}' changed while the step was processed; resubmit it",
                    request.session_id
                ));
                return Err(reject_orphaned(error, &created_tunnel));
            }
            let applied = state
                .context
                .with_vault_value(|vault| engine.apply(event, Some(vault)))
                .map_err(ApiError::from)
                .and_then(|inner| inner.map_err(ApiError::from));
            match applied {
                Ok(step) => step,
                Err(error) => return Err(reject_orphaned(error, &created_tunnel)),
            }
        };
        outcome == hl_wizard::StepOutcome::NeedsCloudflareCredentials
    };
    if !needs_cloudflare {
        state.totp_seeds.lock().await.remove(&request.session_id);
    }
    let mut guard = state.wizards.lock().await;
    let engine = guard
        .get_mut(&request.session_id, now_unix())
        .ok_or_else(|| ApiError::not_found(inactive_session(&request.session_id)))?;
    let value = describe(&state, &request.session_id, engine, needs_cloudflare).await?;
    Ok(Json(value))
}

/// Shared message for a session that vanished between submit phases.
fn inactive_session(session_id: &str) -> String {
    format!("wizard session '{session_id}' is not active or expired")
}

/// Logs and appends operator recovery instructions for a tunnel created
/// before a rejected wizard event.
fn reject_orphaned(error: ApiError, created_tunnel: &Option<String>) -> ApiError {
    let Some(name) = created_tunnel else {
        return error;
    };
    tracing::warn!(
        tunnel = %name,
        "wizard event rejected after Cloudflare tunnel creation; remove the orphaned tunnel from the Cloudflare account"
    );
    error.append_message(&format!(
        " Cloudflare tunnel '{name}' was already created and is now orphaned; delete it in the Cloudflare dashboard or API before retrying."
    ))
}

async fn verify_cloudflare(
    context: &DaemonContext,
    secrets: &BTreeMap<String, String>,
) -> Result<(), ApiError> {
    let token = required(secrets, DEFAULT_CF_API_TOKEN_KEY)?;
    let account = required(secrets, DEFAULT_CF_ACCOUNT_ID_KEY)?;
    let zone = required(secrets, DEFAULT_CF_ZONE_ID_KEY)?;
    context
        .cloudflare_client(token, account, zone)
        .verify_zone()
        .await
        .map_err(|error| ApiError::bad_request(format!("Cloudflare check failed: {error}")))
}

fn required(secrets: &BTreeMap<String, String>, key: &str) -> Result<String, ApiError> {
    secrets
        .get(key)
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| ApiError::bad_request(format!("missing Cloudflare value {key}")))
}
