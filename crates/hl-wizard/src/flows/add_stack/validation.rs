use std::collections::BTreeMap;

use hl_core::{Exposure, VolumeMapping};
use hl_inspect::InspectedSource;
use hl_secrets::VaultData;

use crate::data::AddStackData;
use crate::error::{WizardError, WizardResult};
use crate::gates::{self, exposure_requires_cloudflare};

pub(super) fn require_stack_name(name: &str) -> WizardResult<String> {
    let trimmed = name.trim();
    let valid = !trimmed.is_empty()
        && trimmed.chars().all(|character| {
            character.is_ascii_lowercase()
                || character.is_ascii_digit()
                || matches!(character, '-' | '_')
        })
        && trimmed
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_lowercase() || first.is_ascii_digit());
    if valid {
        Ok(trimmed.to_owned())
    } else {
        Err(WizardError::Validation(
            "stack name must use lowercase ASCII letters, digits, '-' or '_'".into(),
        ))
    }
}

pub(super) fn require_location(location: &str) -> WizardResult<String> {
    let trimmed = location.trim();
    if trimmed.is_empty() {
        Err(WizardError::Validation(
            "source location cannot be empty".into(),
        ))
    } else {
        Ok(trimmed.to_owned())
    }
}

pub(super) fn require_service_selection(
    data: &mut AddStackData,
    inspected: InspectedSource,
    services: &[String],
    published_port: u16,
) -> WizardResult<()> {
    if inspected.services.is_empty() {
        return Err(WizardError::Validation(
            "inspected source did not report any services".into(),
        ));
    }
    if published_port == 0 {
        return Err(WizardError::Validation(
            "published port must be greater than zero".into(),
        ));
    }
    if services.is_empty() {
        return Err(WizardError::Validation(
            "select at least one service".into(),
        ));
    }
    for name in services {
        if !inspected
            .services
            .iter()
            .any(|service| &service.name == name)
        {
            return Err(WizardError::Validation(format!(
                "service '{name}' was not discovered during inspection"
            )));
        }
    }
    data.selected_services = services.to_vec();
    data.published_port = Some(published_port);
    data.inspected = Some(inspected);
    Ok(())
}

pub(super) fn require_subdomain(
    exposure: Exposure,
    subdomain: &str,
) -> WizardResult<Option<String>> {
    if exposure == Exposure::Internal {
        return Ok(None);
    }
    let trimmed = subdomain.trim();
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) {
        return Err(WizardError::Validation(
            "exposure tier requires a non-empty subdomain".into(),
        ));
    }
    Ok(Some(trimmed.to_owned()))
}

pub(super) fn cloudflare_available(data: &AddStackData, vault: Option<&VaultData>) -> bool {
    gates::secrets_contain_cloudflare(&data.cloudflare_credentials)
        || vault.is_some_and(gates::vault_has_cloudflare)
}

pub(super) fn require_pending_cloudflare(data: &AddStackData) -> WizardResult<()> {
    let exposure = data.exposure.ok_or_else(|| {
        WizardError::InvalidTransition(
            "Cloudflare credentials were supplied before exposure".into(),
        )
    })?;
    if !exposure_requires_cloudflare(exposure) {
        return Err(WizardError::InvalidTransition(format!(
            "exposure tier {exposure:?} does not require Cloudflare credentials"
        )));
    }
    Ok(())
}

pub(super) fn validate_secrets(secrets: &BTreeMap<String, String>) -> WizardResult<()> {
    for (key, value) in secrets {
        if !is_env_key(key) {
            return Err(WizardError::Validation(format!(
                "invalid environment key '{key}'"
            )));
        }
        if value.trim().is_empty() {
            return Err(WizardError::Validation(format!(
                "secret '{key}' cannot be empty"
            )));
        }
    }
    Ok(())
}

fn is_env_key(key: &str) -> bool {
    let mut characters = key.chars();
    let valid_first = characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_');
    valid_first && characters.all(|rest| rest.is_ascii_alphanumeric() || rest == '_')
}

pub(super) fn validate_volumes(volumes: &[VolumeMapping]) -> WizardResult<()> {
    for volume in volumes {
        let host = volume.host_subpath.trim();
        let unsafe_host = host.is_empty()
            || host.starts_with('/')
            || host.contains('\\')
            || host.split('/').any(|part| part.is_empty() || part == "..");
        if unsafe_host {
            return Err(WizardError::Validation(format!(
                "volume host subpath '{}' must be a safe relative path",
                volume.host_subpath
            )));
        }
        if !volume.container_path.starts_with('/') {
            return Err(WizardError::Validation(format!(
                "volume container path '{}' must be absolute",
                volume.container_path
            )));
        }
        if volume.container_service.trim().is_empty() {
            return Err(WizardError::Validation(
                "volume mapping requires a container service".into(),
            ));
        }
    }
    Ok(())
}
