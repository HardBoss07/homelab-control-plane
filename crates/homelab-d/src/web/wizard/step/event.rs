use hl_wizard::{WizardEngine, WizardEvent};

use crate::clock::now_unix;
use crate::web::{ApiError, WebState};

use super::StepInput;

impl StepInput {
    pub(crate) async fn into_event(
        self,
        state: &WebState,
        engine: &WizardEngine,
    ) -> Result<WizardEvent, ApiError> {
        let event = match self {
            Self::HostPrerequisites { verified } => {
                WizardEvent::HostPrerequisitesVerified { verified }
            }
            Self::MasterKeyBackup { confirmed } => WizardEvent::MasterKeyConfirmed { confirmed },
            Self::NodeIdentity { name } => WizardEvent::NodeIdentity { name },
            Self::RootDomain { domain } => WizardEvent::RootDomain { domain },
            Self::TailscaleIp { ip } => WizardEvent::TailscaleIp { ip },
            Self::TotpEnrollment { code } => {
                let seed = state
                    .totp_seeds
                    .lock()
                    .await
                    .get_or_create(&engine.session().id, now_unix());
                WizardEvent::TotpEnrollment {
                    seed: seed.to_vec(),
                    verification_code: code,
                    unix_time: now_unix(),
                }
            }
            Self::AdminCredentials {
                secrets,
                restic_repository,
            } => WizardEvent::AdminCredentials {
                secrets,
                restic_repository,
            },
            Self::AccessEmails { emails } => WizardEvent::AccessEmails {
                emails: emails
                    .split(',')
                    .map(str::trim)
                    .filter(|email| !email.is_empty())
                    .map(str::to_owned)
                    .collect(),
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
                tunnel_id,
                credentials_json,
            } => WizardEvent::TunnelConfigured {
                tunnel_id,
                credentials_json: zeroize::Zeroizing::new(credentials_json),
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
