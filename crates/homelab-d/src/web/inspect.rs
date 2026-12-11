//! Inspects wizard source selections so the console can offer service choices.

use std::path::PathBuf;
use std::process::Command;

use hl_core::{PathLayout, SHALLOW_CLONE_DEPTH, SourceType};
use hl_inspect::{InspectedSource, ServiceInfo, SourceStrategy, find_preset, inspect_directory};
use hl_wizard::AddStackData;

use super::ApiError;

pub(super) fn inspect(
    data: &AddStackData,
    layout: &PathLayout,
) -> Result<InspectedSource, ApiError> {
    if let Some(existing) = &data.inspected {
        return Ok(existing.clone());
    }
    let stack = data
        .stack_name
        .as_deref()
        .ok_or_else(|| ApiError::bad_request("stack name is not set yet"))?;
    let location = data
        .location
        .as_deref()
        .ok_or_else(|| ApiError::bad_request("source location is not set yet"))?;

    let inspected = match source_type(data)? {
        SourceType::Preset => find_preset(&layout.presets_dir(), location)
            .map_err(|error| ApiError::bad_request(error.to_string()))?
            .ok_or_else(|| ApiError::bad_request(format!("preset '{location}' was not found")))?
            .to_inspected_source(),
        SourceType::Image => {
            let mut source = InspectedSource::new(SourceStrategy::PresetImage);
            source
                .services
                .push(ServiceInfo::new(stack, Some(location.to_owned())));
            source
        }
        SourceType::Git => {
            let dir = checkout(layout, stack, location)?;
            inspect_directory(&dir).map_err(|error| ApiError::bad_request(error.to_string()))?
        }
    };
    Ok(inspected)
}

fn source_type(data: &AddStackData) -> Result<SourceType, ApiError> {
    data.source_type
        .ok_or_else(|| ApiError::bad_request("source type is not set yet"))
}

fn checkout(layout: &PathLayout, stack: &str, repo: &str) -> Result<PathBuf, ApiError> {
    let dir = layout.stack_source_dir(stack);
    if dir.is_dir() && has_source_file(&dir) {
        return Ok(dir);
    }
    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent).map_err(|error| {
            ApiError::bad_request(format!("failed to create source dir: {error}"))
        })?;
    }
    let output = Command::new("git")
        .args(["clone", "--depth", SHALLOW_CLONE_DEPTH, repo])
        .arg(&dir)
        .output()
        .map_err(|error| ApiError::bad_request(format!("failed to run git clone: {error}")))?;
    if !output.status.success() {
        return Err(ApiError::bad_request(format!(
            "git clone failed for {repo}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(dir)
}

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
