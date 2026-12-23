//! Typed per-step wizard input. Replaces the untyped JSON event endpoint.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use hl_core::{
    BuildMode, DEFAULT_CF_ACCOUNT_ID_KEY, DEFAULT_CF_API_TOKEN_KEY, DEFAULT_CF_ZONE_ID_KEY,
    Exposure, SourceType, VolumeMapping,
};
use serde::Deserialize;
use serde_json::Value;

use super::describe;
mod event;
use crate::clock::now_unix;
use crate::context::DaemonContext;
use crate::web::{ApiError, WebState};

/// Body shared by `POST /api/wizard/init/step` and `/api/wizard/add/step`.
#[derive(Debug, Deserialize)]
pub struct StepRequest {
    pub session_id: String,
    #[serde(flatten)]
    pub input: StepInput,
}

/// How the operator supplies the Cloudflare Tunnel during TunnelSetup,
/// mirroring the `hl-cli` choices: server-side create, reuse of an
/// existing tunnel, or manual (bring your own) credentials.
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum TunnelMode {
    #[default]
    Manual,
    Create,
    Reuse,
}

/// One validated wizard step payload, tagged by the `step` field.
#[derive(Debug, Deserialize)]
#[serde(tag = "step", rename_all = "kebab-case")]
pub enum StepInput {
    HostPrerequisites {
        #[serde(default)]
        verified: bool,
    },
    MasterKeyBackup {
        #[serde(default)]
        secret_saved: bool,
        #[serde(default)]
        recipient_saved: bool,
    },
    NodeIdentity {
        name: String,
    },
    RootDomain {
        domain: String,
    },
    TailscaleIp {
        ip: String,
    },
    TotpEnrollment {
        code: String,
    },
    AdminCredentials {
        #[serde(default)]
        restic_repository: Option<String>,
        #[serde(default)]
        restic_password: Option<String>,
        #[serde(default)]
        web_api_token_saved: bool,
        #[serde(default)]
        webhook_secret_saved: bool,
    },
    AccessEmails {
        #[serde(default)]
        emails: String,
        #[serde(default)]
        confirm_empty: bool,
    },
    SourceSelected {
        stack_name: String,
        source_type: SourceType,
        location: String,
        build_mode: BuildMode,
    },
    ServicesSelected {
        #[serde(default)]
        services: Vec<String>,
        published_port: u16,
    },
    ExposureSelected {
        exposure: Exposure,
        #[serde(default)]
        subdomain: String,
    },
    CloudflareCredentials {
        #[serde(default)]
        secrets: BTreeMap<String, String>,
    },
    TunnelSetup {
        #[serde(default)]
        mode: TunnelMode,
        #[serde(default)]
        tunnel_name: String,
        #[serde(default)]
        tunnel_id: String,
        #[serde(default)]
        credentials_json: String,
    },
    SecretsProvided {
        #[serde(default)]
        secrets: BTreeMap<String, String>,
    },
    VolumesSelected {
        #[serde(default)]
        volumes: Vec<VolumeMapping>,
    },
    BackupHookSelected {
        #[serde(default)]
        hook: Option<String>,
    },
    DeploymentSelected {
        #[serde(default)]
        auto_deploy: bool,
        #[serde(default)]
        branch: Option<String>,
    },
    Back,
}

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
    if let StepInput::CloudflareCredentials { secrets } = &request.input {
        verify_cloudflare(&state.context, secrets).await?;
    }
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
            engine.session().clone()
        };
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
                warn_orphaned(created_tunnel);
                return Err(ApiError::not_found(inactive_session(&request.session_id)));
            };
            if !session.snapshot_matches(engine.session()) {
                warn_orphaned(created_tunnel);
                return Err(ApiError::bad_request(format!(
                    "wizard session '{}' changed while the step was processed; resubmit it",
                    request.session_id
                )));
            }
            let applied = state
                .context
                .with_vault_value(|vault| engine.apply(event, Some(vault)))
                .map_err(ApiError::from)
                .and_then(|inner| inner.map_err(ApiError::from));
            match applied {
                Ok(step) => step,
                Err(error) => {
                    warn_orphaned(created_tunnel);
                    return Err(error);
                }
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

/// Warns about a Cloudflare tunnel orphaned by a rejected wizard event.
fn warn_orphaned(name: Option<String>) {
    if let Some(name) = name {
        tracing::warn!(
            tunnel = %name,
            "wizard event rejected after Cloudflare tunnel creation; remove the orphaned tunnel from the Cloudflare account"
        );
    }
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
