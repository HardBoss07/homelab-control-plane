//! Shared source inspection and Git checkout for stack onboarding.
//!
//! Both `hl-cli` and the `homelab-d` web console route stack source
//! inspection through this module. It spawns `git` for Git sources,
//! consistent with the journal and transaction filesystem I/O that
//! `hl-wizard` already performs.

use std::path::PathBuf;
use std::process::Command;

use hl_core::{PathLayout, SHALLOW_CLONE_DEPTH, SourceType, create_dir_handoff, handoff_tree};
use hl_inspect::{InspectedSource, ServiceInfo, SourceStrategy, find_preset, inspect_directory};

use crate::data::AddStackData;
use crate::error::{WizardError, WizardResult};

/// Returns the inspection result for a wizard selection, cloning Git sources
/// when the stack checkout is not cached yet.
pub fn inspected(data: &AddStackData, layout: &PathLayout) -> WizardResult<InspectedSource> {
    if let Some(existing) = &data.inspected {
        return Ok(existing.clone());
    }

    let stack = data.stack_name.as_deref().ok_or_else(|| {
        WizardError::MissingPrerequisite("stack name is missing from the wizard session".to_owned())
    })?;
    let location = data.location.as_deref().ok_or_else(|| {
        WizardError::MissingPrerequisite(
            "source location is missing from the wizard session".to_owned(),
        )
    })?;
    let source_type = data
        .source_type
        .ok_or_else(|| WizardError::MissingPrerequisite("source type is missing".to_owned()))?;

    match source_type {
        SourceType::Preset => {
            let preset = find_preset(&layout.presets_dir(), location)?.ok_or_else(|| {
                WizardError::MissingPrerequisite(format!("preset '{location}' was not found"))
            })?;
            Ok(preset.to_inspected_source())
        }
        SourceType::Image => {
            let mut source = InspectedSource::new(SourceStrategy::PresetImage);
            source
                .services
                .push(ServiceInfo::new(stack, Some(location.to_owned())));
            Ok(source)
        }
        SourceType::Git => {
            let dir = ensure_git_checkout(layout, stack, location)?;
            inspect_directory(&dir).map_err(|error| {
                WizardError::Validation(format!(
                    "failed to inspect the checkout at {}: {error}",
                    dir.display()
                ))
            })
        }
    }
}

/// Clones a Git repository into `sources/<stack>` once, then reuses the checkout.
pub fn ensure_git_checkout(layout: &PathLayout, stack: &str, repo: &str) -> WizardResult<PathBuf> {
    let dir = layout.stack_source_dir(stack);
    if dir.is_dir() && has_source_file(&dir) {
        return Ok(dir);
    }

    if let Some(parent) = dir.parent() {
        create_dir_handoff(parent).map_err(|error| {
            WizardError::Validation(format!("failed to create {}: {error}", parent.display()))
        })?;
    }
    let output = Command::new("git")
        .args(["clone", "--depth", SHALLOW_CLONE_DEPTH])
        .arg(repo)
        .arg(&dir)
        .output()
        .map_err(|error| {
            WizardError::Validation(format!(
                "failed to run git clone. Install git and retry: {error}"
            ))
        })?;
    if !output.status.success() {
        return Err(WizardError::Validation(format!(
            "git clone failed for {repo}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    // A root-invoked clone must hand the whole checkout to the service
    // account so the daemon can fast-forward it later in place.
    handoff_tree(&dir)?;
    Ok(dir)
}

/// Returns true when the directory holds a Compose file or a Dockerfile.
fn has_source_file(dir: &std::path::Path) -> bool {
    [
        "compose.yml",
        "compose.yaml",
        "docker-compose.yml",
        "docker-compose.yaml",
        "Dockerfile",
    ]
    .iter()
    .any(|name| dir.join(name).is_file())
}
