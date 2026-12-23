use std::collections::BTreeMap;

use hl_core::{GITHUB_WEBHOOK_SECRET_KEY, WEB_API_TOKEN_KEY};
use hl_wizard::{WizardEvent, WizardSession};

use crate::clock::now_unix;
use crate::web::{ApiError, WebState};

use super::super::{admin, tunnel};
use super::StepInput;

impl StepInput {
    /// Builds the wizard event for this input. The second tuple element
    /// names a Cloudflare tunnel created server side, so the caller can
    /// warn about an orphaned tunnel if the event is later rejected.
    pub(crate) async fn into_event(
        self,
        state: &WebState,
        session: &WizardSession,
    ) -> Result<(WizardEvent, Option<String>), ApiError> {
        let mut created_tunnel = None;
        let event = match self {
            Self::HostPrerequisites { verified } => {
                WizardEvent::HostPrerequisitesVerified { verified }
            }
            Self::MasterKeyBackup {
                secret_saved,
                recipient_saved,
            } => {
                // Two separate gates, mirroring the CLI flow: the secret key
                // and the public recipient must each be confirmed saved
                // before the step advances.
                if !secret_saved || !recipient_saved {
                    return Err(ApiError::bad_request(
                        "save both the master age secret key and the public recipient before continuing",
                    ));
                }
                WizardEvent::MasterKeyConfirmed { confirmed: true }
            }
            Self::NodeIdentity { name } => WizardEvent::NodeIdentity { name },
            Self::RootDomain { domain } => WizardEvent::RootDomain { domain },
            Self::TailscaleIp { ip } => WizardEvent::TailscaleIp { ip },
            Self::TotpEnrollment { code } => {
                let seed = state
                    .totp_seeds
                    .lock()
                    .await
                    .get_or_create(&session.id, now_unix());
                WizardEvent::TotpEnrollment {
                    seed: seed.to_vec(),
                    verification_code: code,
                    unix_time: now_unix(),
                }
            }
            Self::AdminCredentials {
                restic_repository,
                restic_password,
                web_api_token_saved,
                webhook_secret_saved,
            } => {
                // Both generated secrets must be confirmed stored before the
                // step advances, mirroring the two CLI confirm prompts. The
                // stored pair is injected here so the committed values match
                // what the operator saw; the engine never generates its own.
                if !web_api_token_saved || !webhook_secret_saved {
                    return Err(ApiError::bad_request(
                        "save both generated admin secrets to your password manager before continuing",
                    ));
                }
                let repository = match restic_repository {
                    Some(repository) if !repository.trim().is_empty() => {
                        let trimmed = repository.trim().to_owned();
                        hl_core::validation::validate_restic_repository(&trimmed)
                            .map_err(|error| {
                                ApiError::bad_request(format!(
                                    "Invalid Restic repository: {error}. Use an absolute local path or a local:, s3:, b2:, rest:, sftp:, rclone:, gs:, or azure: URI."
                                ))
                            })?;
                        let password = restic_password.unwrap_or_default();
                        if password.trim().is_empty() {
                            return Err(admin::missing_password(&trimmed, state.layout().root()));
                        }
                        // Preserve the operator's exact password: only the
                        // empty check trims, the stored value does not.
                        Some((trimmed, password))
                    }
                    _ => None,
                };
                let secrets = state
                    .admin_secrets
                    .lock()
                    .await
                    .get_or_create(&session.id, now_unix());
                let mut event_secrets = BTreeMap::from([
                    (
                        WEB_API_TOKEN_KEY.to_owned(),
                        secrets.web_api_token.to_string(),
                    ),
                    (
                        GITHUB_WEBHOOK_SECRET_KEY.to_owned(),
                        secrets.webhook_secret.to_string(),
                    ),
                ]);
                let mut stored_repository = None;
                if let Some((repository, password)) = repository {
                    event_secrets.insert("RESTIC_PASSWORD".to_owned(), password);
                    stored_repository = Some(repository);
                }
                WizardEvent::AdminCredentials {
                    secrets: event_secrets,
                    restic_repository: stored_repository,
                }
            }
            Self::AccessEmails {
                emails,
                confirm_empty,
            } => {
                let parsed: Vec<String> = emails
                    .split(',')
                    .map(str::trim)
                    .filter(|email| !email.is_empty())
                    .map(str::to_owned)
                    .collect();
                for email in &parsed {
                    hl_core::validation::validate_email(email).map_err(|error| {
                        ApiError::bad_request(format!("Invalid email '{email}': {error}"))
                    })?;
                }
                // An empty list fails closed: Cloudflare Access creates no
                // policy and denies every request to control.<domain> until
                // emails are configured, so the operator must confirm it.
                if parsed.is_empty() && !confirm_empty {
                    return Err(ApiError::bad_request(
                        "No emails provided. An empty list fails closed: Cloudflare Access creates no policy and denies every request to control.<domain> until emails are configured. Confirm the empty list to continue.",
                    ));
                }
                WizardEvent::AccessEmails { emails: parsed }
            }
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
                let data = session
                    .add_stack_data()
                    .ok_or_else(|| ApiError::bad_request("not an add-stack session"))?;
                let inspected = hl_wizard::inspected(data, state.layout())?;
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
            Self::TunnelSetup {
                mode,
                tunnel_name,
                tunnel_id,
                credentials_json,
            } => match mode {
                // Create mode builds the tunnel server-side from the
                // session's Cloudflare credentials, exactly like the CLI.
                super::TunnelMode::Create => {
                    let client = tunnel::session_tunnel_client(session, &state.context)?;
                    let name = if tunnel_name.trim().is_empty() {
                        tunnel::default_tunnel_name(session)
                    } else {
                        tunnel_name.trim().to_owned()
                    };
                    let created = client.create_tunnel(&name).await.map_err(|error| {
                        ApiError::bad_request(format!("Cloudflare tunnel create failed: {error}"))
                    })?;
                    // Track the name so the caller can warn about an
                    // orphaned tunnel if this event is rejected after
                    // creation.
                    created_tunnel = Some(name);
                    WizardEvent::TunnelConfigured {
                        tunnel_id: created.id,
                        credentials_json: created.credentials_json,
                    }
                }
                // Reuse and manual modes take the selected tunnel id and the
                // credentials document; both are validated here before the
                // event is emitted so empty input fails early.
                super::TunnelMode::Reuse | super::TunnelMode::Manual => {
                    let tunnel_id = tunnel::require_tunnel_id(&tunnel_id)?;
                    tunnel::validate_credentials(&credentials_json)?;
                    WizardEvent::TunnelConfigured {
                        tunnel_id,
                        credentials_json: zeroize::Zeroizing::new(credentials_json),
                    }
                }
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
        Ok((event, created_tunnel))
    }
}
