use std::path::PathBuf;
use std::process::Command;

use anyhow::{Context, Result, bail};
use hl_core::{PathLayout, SHALLOW_CLONE_DEPTH, SourceType};
use hl_inspect::{InspectedSource, ServiceInfo, SourceStrategy, find_preset, inspect_directory};
use hl_wizard::AddStackData;

/// Returns the inspection result for a wizard selection, cloning Git sources if needed.
pub fn inspected(data: &AddStackData, layout: &PathLayout) -> Result<InspectedSource> {
    if let Some(existing) = &data.inspected {
        return Ok(existing.clone());
    }

    let stack = data
        .stack_name
        .as_deref()
        .context("stack name is missing from the wizard session")?;
    let location = data
        .location
        .as_deref()
        .context("source location is missing from the wizard session")?;

    match data.source_type.context("source type is missing")? {
        SourceType::Preset => {
            let preset = find_preset(&layout.presets_dir(), location)?
                .with_context(|| format!("preset '{location}' was not found"))?;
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
            inspect_directory(&dir)
                .with_context(|| format!("failed to inspect the checkout at {}", dir.display()))
        }
    }
}

/// Clones a Git repository into `sources/<stack>` once, then reuses it.
pub fn ensure_git_checkout(layout: &PathLayout, stack: &str, repo: &str) -> Result<PathBuf> {
    let dir = layout.stack_source_dir(stack);
    if dir.is_dir() && has_source_file(&dir) {
        return Ok(dir);
    }

    if let Some(parent) = dir.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    let output = Command::new("git")
        .args(["clone", "--depth", SHALLOW_CLONE_DEPTH])
        .arg(repo)
        .arg(&dir)
        .output()
        .context("failed to run git clone. Install git and retry")?;
    if !output.status.success() {
        bail!(
            "git clone failed for {repo}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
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
