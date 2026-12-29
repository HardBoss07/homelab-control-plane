use std::fs;
use std::path::PathBuf;

use hl_core::{PathLayout, SourceType, StackConfig, atomic_write_str};
use serde_json::Value;

use crate::error::{DockerError, DockerResult};

pub mod database;
pub mod init_perms;
pub mod override_gen;
pub mod preset_env;
pub mod standalone;
pub mod yaml;

/// Which Compose layout the renderer produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposeStrategy {
    /// Thin override layered over an upstream Compose repository.
    Override,
    /// Complete Compose file for Dockerfile-only repositories and presets.
    Standalone,
}

/// Rendered Compose artifact written to the runtime directory.
#[derive(Debug, Clone)]
pub struct ComposeArtifact {
    pub strategy: ComposeStrategy,
    pub path: PathBuf,
    pub yaml: String,
}

/// Chooses whether the stack needs an override or a standalone Compose file.
#[must_use]
pub fn choose_strategy(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
) -> ComposeStrategy {
    if stack.source_type == SourceType::Git
        && yaml::source_compose_file(layout, stack_name).is_some()
    {
        ComposeStrategy::Override
    } else {
        ComposeStrategy::Standalone
    }
}

/// Renders the Compose document for a stack without writing it.
pub fn render_compose(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
) -> DockerResult<(ComposeStrategy, Value)> {
    match choose_strategy(layout, stack_name, stack) {
        ComposeStrategy::Override => Ok((
            ComposeStrategy::Override,
            override_gen::render_override(layout, stack_name, stack)?,
        )),
        ComposeStrategy::Standalone => Ok((
            ComposeStrategy::Standalone,
            standalone::render_standalone(layout, stack_name, stack)?,
        )),
    }
}

/// Renders the Compose document as YAML.
pub fn render_compose_yaml(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
) -> DockerResult<(ComposeStrategy, String)> {
    let (strategy, document) = render_compose(layout, stack_name, stack)?;
    Ok((strategy, serde_yaml_ng::to_string(&document)?))
}

/// Atomically writes the generated Compose file into `runtime/stacks/<stack>/`.
pub fn write_stack_compose(
    layout: &PathLayout,
    stack_name: &str,
    stack: &StackConfig,
) -> DockerResult<ComposeArtifact> {
    let (strategy, yaml) = render_compose_yaml(layout, stack_name, stack)?;
    let path = match strategy {
        ComposeStrategy::Override => yaml::override_file_path(layout, stack_name),
        ComposeStrategy::Standalone => yaml::standalone_file_path(layout, stack_name),
    };

    let dir = layout.runtime_stack_dir(stack_name);
    fs::create_dir_all(&dir).map_err(|source| DockerError::Io { path: dir, source })?;
    atomic_write_str(&path, &yaml)?;

    Ok(ComposeArtifact {
        strategy,
        path,
        yaml,
    })
}
