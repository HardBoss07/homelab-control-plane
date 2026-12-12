//! Typed per-step wizard input. Replaces the untyped JSON event endpoint.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Path as RoutePath, State};
use hl_core::{BuildMode, Exposure, SourceType, VolumeMapping};
use hl_ingress::CloudflareClient;
use hl_wizard::{WizardEngine, WizardEvent};
use serde::Deserialize;
use serde_json::Value;

use super::describe;
use crate::clock::now_unix;
use crate::web::{ApiError, WebState, inspect};

/// Body shared by `POST /api/wizard/init/step` and `/api/wizard/add/step`.
#[derive(Debug, Deserialize)]
pub struct StepRequest {
    pub session_id: String,
    #[serde(flatten)]
    pub input: StepInput,
}

/// One validated wizard step payload, tagged by the `step` field.
#[derive(Debug, Deserialize)]
#[serde(tag = "step", rename_all = "kebab-case")]
pub enum StepInput {
    NodeIdentity {
        name: String,
    },
    RootDomain {
        domain: String,
    },
    TailscaleIp {
        ip: String,
    },
    TotpEnrollment,
    AdminCredentials {
        #[serde(default)]
        secrets: BTreeMap<String, String>,
        #[serde(default)]
        restic_repository: Option<String>,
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
        verify_cloudflare(secrets).await?;
    }
    let needs_cloudflare = {
        let mut guard = state.wizards.lock().await;
        let engine = guard
            .get_mut(&request.session_id, now_unix())
            .ok_or_else(|| {
                ApiError::not_found(format!(
                    "wizard session '{}' is not active",
                    request.session_id
                ))
            })?;
        if engine.session().flow_label() != expected {
            return Err(ApiError::bad_request(
                "wizard session belongs to another flow",
            ));
        }
        let event = request.input.into_event(&state, engine).await?;
        let outcome = state
            .context
            .with_vault_value(|vault| engine.apply(event, Some(vault)))??;
        outcome == hl_wizard::StepOutcome::NeedsCloudflareCredentials
    };
    if !needs_cloudflare {
        state.totp_seeds.lock().await.remove(&request.session_id);
    }
    let mut guard = state.wizards.lock().await;
    let engine = guard
        .get_mut(&request.session_id, now_unix())
        .ok_or_else(|| ApiError::not_found("wizard session expired"))?;
    let value = describe(&state, &request.session_id, engine, needs_cloudflare).await?;
    Ok(Json(value))
}

async fn verify_cloudflare(secrets: &BTreeMap<String, String>) -> Result<(), ApiError> {
    let token = required(secrets, "CF_API_TOKEN")?;
    let account = required(secrets, "CF_ACCOUNT_ID")?;
    let zone = required(secrets, "CF_ZONE_ID")?;
    required(secrets, "CF_TUNNEL_ID")?;
    CloudflareClient::new(token, account, zone)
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

impl StepInput {
    async fn into_event(
        self,
        state: &WebState,
        engine: &WizardEngine,
    ) -> Result<WizardEvent, ApiError> {
        let event = match self {
            Self::NodeIdentity { name } => WizardEvent::NodeIdentity { name },
            Self::RootDomain { domain } => WizardEvent::RootDomain { domain },
            Self::TailscaleIp { ip } => WizardEvent::TailscaleIp { ip },
            Self::TotpEnrollment => {
                let seed = state
                    .totp_seeds
                    .lock()
                    .await
                    .get_or_create(&engine.session().id, now_unix());
                WizardEvent::TotpEnrollment {
                    seed: seed.to_vec(),
                }
            }
            Self::AdminCredentials {
                secrets,
                restic_repository,
            } => WizardEvent::AdminCredentials {
                secrets,
                restic_repository,
            },
            Self::SourceSelected {
                stack_name,
                source_type,
                location,
                build_mode,
            } => WizardEvent::SourceSelected {
                stack_name,
                source_type,
                location,
                build_mode,
            },
            Self::ServicesSelected {
                services,
                published_port,
            } => {
                let data = engine
                    .session()
                    .add_stack_data()
                    .ok_or_else(|| ApiError::bad_request("not an add-stack session"))?;
                let inspected = inspect::inspect(data, state.layout())?;
                WizardEvent::ServicesSelected {
                    inspected,
                    services,
                    published_port,
                }
            }
            Self::ExposureSelected {
                exposure,
                subdomain,
            } => WizardEvent::ExposureSelected {
                exposure,
                subdomain,
            },
            Self::CloudflareCredentials { secrets } => WizardEvent::CloudflareCredentials {
                secrets,
                verified: true,
            },
            Self::SecretsProvided { secrets } => WizardEvent::SecretsProvided { secrets },
            Self::VolumesSelected { volumes } => WizardEvent::VolumesSelected { volumes },
            Self::BackupHookSelected { hook } => WizardEvent::BackupHookSelected { hook },
            Self::DeploymentSelected {
                auto_deploy,
                branch,
            } => WizardEvent::DeploymentSelected {
                auto_deploy,
                branch,
            },
            Self::Back => WizardEvent::Back,
        };
        Ok(event)
    }
}
