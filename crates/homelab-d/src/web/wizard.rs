//! JSON endpoints wrapping the shared `hl-wizard` state machine.

mod pending;
mod step;

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use axum::http::StatusCode;
use hl_core::RANDOM_ID_BYTES;
use hl_secrets::TotpSeed;
use hl_wizard::{WizardEngine, WizardStep};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ApiError, WebState};
use crate::clock::now_unix;

pub(super) use pending::{pending, resume};
pub(crate) use step::submit;

/// Request body for starting a wizard flow.
#[derive(Debug, Deserialize)]
pub struct StartRequest {
    flow: String,
}

pub(super) async fn start(
    State(state): State<Arc<WebState>>,
    Json(body): Json<StartRequest>,
) -> Result<Json<Value>, ApiError> {
    if body.flow == "init" && !init_identity_available(&state) {
        return Err(init_identity_error());
    }
    let id = new_session_id();
    let created_at = now_unix();
    let mut engine = match body.flow.as_str() {
        "init" => WizardEngine::start_init(state.layout().clone(), &id, created_at)?,
        "add" => WizardEngine::start_add_stack(state.layout().clone(), &id, created_at)?,
        other => {
            return Err(ApiError::bad_request(format!(
                "unknown wizard flow '{other}', expected 'init' or 'add'"
            )));
        }
    };
    let value = describe(&state, &id, &mut engine, false).await?;
    if let Err(engine) = state.wizards.lock().await.insert(id, engine, created_at) {
        engine.discard()?;
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "too many active wizard sessions; finish or abort one first",
        ));
    }
    Ok(Json(value))
}

pub(super) async fn inspect_session(
    State(state): State<Arc<WebState>>,
    RoutePath(id): RoutePath<String>,
) -> Result<Json<Value>, ApiError> {
    let mut guard = state.wizards.lock().await;
    let engine = guard
        .get_mut(&id, now_unix())
        .ok_or_else(|| ApiError::not_found(format!("wizard session '{id}' is not active")))?;
    let value = describe(&state, &id, engine, false).await?;
    Ok(Json(value))
}

pub(super) async fn commit(
    State(state): State<Arc<WebState>>,
    RoutePath(id): RoutePath<String>,
) -> Result<Json<Value>, ApiError> {
    let engine = state
        .wizards
        .lock()
        .await
        .remove(&id)
        .ok_or_else(|| ApiError::not_found(format!("wizard session '{id}' is not active")))?;
    if engine.session().flow_label() == "init" && !init_identity_available(&state) {
        engine.discard()?;
        return Err(init_identity_error());
    }
    let identity = hl_secrets::load_identity(state.layout())
        .map_err(|error| ApiError::from(crate::error::DaemonError::Secrets(error)))?;
    let vault_guard = state.vault_lock.lock().await;
    engine.commit(&identity)?;
    drop(vault_guard);
    state.totp_seeds.lock().await.remove(&id);
    Ok(Json(json!({ "session_id": id, "committed": true })))
}

pub(super) async fn abort(
    State(state): State<Arc<WebState>>,
    RoutePath(id): RoutePath<String>,
) -> Result<Json<Value>, ApiError> {
    let engine = state
        .wizards
        .lock()
        .await
        .remove(&id)
        .ok_or_else(|| ApiError::not_found(format!("wizard session '{id}' is not active")))?;
    engine.discard()?;
    state.totp_seeds.lock().await.remove(&id);
    Ok(Json(json!({ "session_id": id, "discarded": true })))
}

pub(super) async fn describe(
    state: &WebState,
    id: &str,
    engine: &mut WizardEngine,
    needs_cloudflare: bool,
) -> Result<Value, ApiError> {
    let session = engine.session();
    let step = session.current_step();
    let mut event_template = template(step);
    let mut extra = Value::Null;

    if step == Some(WizardStep::TotpEnrollment) {
        let seed = state.totp_seeds.lock().await.get_or_create(id, now_unix());
        event_template = json!({
            "TotpEnrollment": { "seed": seed.as_slice(), "verification_code": "" }
        });
        if let Ok(enrollment) = TotpSeed::from_slice(&seed) {
            let issuer = hl_secrets::canonical_totp_issuer(
                session
                    .node_data()
                    .and_then(|data| data.node_name.as_deref()),
            );
            extra = json!({ "otpauth_uri": enrollment.uri(issuer, hl_secrets::TOTP_ACCOUNT)? });
        }
    }

    if step == Some(WizardStep::ServiceSelection)
        && let Some(data) = session.add_stack_data()
    {
        let inspected = hl_wizard::inspected(data, state.layout())?;
        let port = inspected.all_ports().first().copied().unwrap_or(0);
        event_template = json!({
            "ServicesSelected": {
                "inspected": inspected,
                "services": [],
                "published_port": port
            }
        });
        extra = json!({ "discovered": inspected });
    }

    Ok(json!({
        "session_id": id,
        "flow": session.flow_label(),
        "step": step,
        "complete": session.is_complete(),
        "needs_cloudflare": needs_cloudflare,
        "event_template": event_template,
        "details": extra,
    }))
}

fn template(step: Option<WizardStep>) -> Value {
    match step {
        Some(WizardStep::HostPrerequisites) => {
            json!({ "HostPrerequisitesVerified": { "verified": true } })
        }
        Some(WizardStep::MasterKeyBackup) => {
            json!({ "MasterKeyConfirmed": { "confirmed": false } })
        }
        Some(WizardStep::NodeIdentity) => json!({ "NodeIdentity": { "name": "" } }),
        Some(WizardStep::RootDomain) => json!({ "RootDomain": { "domain": "" } }),
        Some(WizardStep::TailscaleIp) => json!({ "TailscaleIp": { "ip": "" } }),
        Some(WizardStep::CloudflareSetup) => {
            json!({ "CloudflareCredentials": { "secrets": {} } })
        }
        Some(WizardStep::TunnelSetup) => json!({
            "TunnelConfigured": { "tunnel_id": "", "credentials_json": "" }
        }),
        Some(WizardStep::AdminCredentials) => json!({
            "AdminCredentials": { "secrets": {}, "restic_repository": null }
        }),
        Some(WizardStep::AccessEmails) => json!({ "AccessEmails": { "emails": "" } }),
        Some(WizardStep::SourceSelection) => json!({
            "SourceSelected": {
                "stack_name": "",
                "source_type": "preset",
                "location": "",
                "build_mode": "image"
            }
        }),
        Some(WizardStep::ExposureTier) => json!({
            "ExposureSelected": { "exposure": "internal", "subdomain": "" }
        }),
        Some(WizardStep::ScopedSecrets) => json!({ "SecretsProvided": { "secrets": {} } }),
        Some(WizardStep::VolumeMapping) => json!({ "VolumesSelected": { "volumes": [] } }),
        Some(WizardStep::BackupHook) => {
            json!({ "BackupHookSelected": { "hook": null } })
        }
        _ => json!({ "Back": null }),
    }
}

fn init_identity_available(state: &WebState) -> bool {
    hl_secrets::identity_path(state.layout()).is_file()
}

fn init_identity_error() -> ApiError {
    ApiError::bad_request(
        "web init requires the master age identity; run `sudo hl-cli init` on the host, then retry",
    )
}

fn new_session_id() -> String {
    let bytes: [u8; RANDOM_ID_BYTES] = rand::random();
    format!("web-{}", hex::encode(bytes))
}
