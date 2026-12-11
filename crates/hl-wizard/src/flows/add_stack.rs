use hl_secrets::VaultData;

use crate::data::wrap_secrets;
use crate::error::{WizardError, WizardResult};
use crate::events::{StepOutcome, WizardEvent};
use crate::gates::{self, exposure_requires_cloudflare};
use crate::steps::{ADD_STACK_STEPS, WizardStep};

mod validation;
use validation::{
    cloudflare_available, require_location, require_pending_cloudflare, require_service_selection,
    require_stack_name, require_subdomain, validate_secrets, validate_volumes,
};

pub fn apply(
    data: &mut crate::data::AddStackData,
    step: WizardStep,
    next_step: &mut usize,
    event: WizardEvent,
    vault: Option<&VaultData>,
) -> WizardResult<StepOutcome> {
    match (step, event) {
        (
            WizardStep::SourceSelection,
            WizardEvent::SourceSelected {
                stack_name,
                source_type,
                location,
                build_mode,
            },
        ) => {
            data.stack_name = Some(require_stack_name(&stack_name)?);
            data.source_type = Some(source_type);
            data.build_mode = Some(build_mode);
            data.location = Some(require_location(&location)?);
        }
        (
            WizardStep::ServiceSelection,
            WizardEvent::ServicesSelected {
                inspected,
                services,
                published_port,
            },
        ) => {
            require_service_selection(data, inspected, &services, published_port)?;
        }
        (
            WizardStep::ExposureTier,
            WizardEvent::ExposureSelected {
                exposure,
                subdomain,
            },
        ) => {
            data.exposure = Some(exposure);
            data.subdomain = require_subdomain(exposure, &subdomain)?;
            if exposure_requires_cloudflare(exposure) && !cloudflare_available(data, vault) {
                return Ok(StepOutcome::NeedsCloudflareCredentials);
            }
        }
        (WizardStep::ExposureTier, WizardEvent::CloudflareCredentials { secrets, verified }) => {
            require_pending_cloudflare(data)?;
            if !verified {
                return Err(WizardError::MissingPrerequisite(
                    "Cloudflare credentials must be verified before continuing".into(),
                ));
            }
            if !gates::map_contains_cloudflare(&secrets) {
                return Err(WizardError::MissingPrerequisite(format!(
                    "Cloudflare credentials require keys {}",
                    gates::REQUIRED_CLOUDFLARE_KEYS.join(", ")
                )));
            }
            data.cloudflare_credentials = wrap_secrets(secrets);
        }
        (WizardStep::ScopedSecrets, WizardEvent::SecretsProvided { secrets }) => {
            validate_secrets(&secrets)?;
            data.secrets = wrap_secrets(secrets);
        }
        (WizardStep::VolumeMapping, WizardEvent::VolumesSelected { volumes }) => {
            validate_volumes(&volumes)?;
            data.volumes = volumes;
        }
        (WizardStep::BackupHook, WizardEvent::BackupHookSelected { hook }) => {
            data.backup_hook = hook
                .map(|hook| hook.trim().to_owned())
                .filter(|hook| !hook.is_empty());
        }
        (
            WizardStep::DeploymentOptions,
            WizardEvent::DeploymentSelected {
                auto_deploy,
                branch,
            },
        ) => {
            data.auto_deploy = Some(auto_deploy);
            data.branch = branch
                .map(|branch| branch.trim().to_owned())
                .filter(|branch| !branch.is_empty());
        }
        (step, event) => {
            return Err(WizardError::InvalidTransition(format!(
                "event {} is not valid at step {}",
                event.kind_name(),
                step.label()
            )));
        }
    }

    *next_step += 1;
    Ok(StepOutcome::Advanced(
        ADD_STACK_STEPS.get(*next_step).copied(),
    ))
}
