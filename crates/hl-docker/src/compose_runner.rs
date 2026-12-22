use std::path::PathBuf;

use hl_core::PathLayout;

use crate::error::{DockerError, DockerResult};
use crate::render::yaml::{
    env_file_path, override_file_path, source_compose_file, standalone_file_path,
};

/// Docker Compose lifecycle action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComposeAction {
    Up,
    Pull,
    Build,
    Down,
    Restart,
}

impl ComposeAction {
    /// Returns the `docker compose` subcommand name.
    #[must_use]
    pub const fn command(self) -> &'static str {
        match self {
            Self::Up => "up",
            Self::Pull => "pull",
            Self::Build => "build",
            Self::Down => "down",
            Self::Restart => "restart",
        }
    }

    /// Returns action-specific flags appended after the subcommand.
    #[must_use]
    pub const fn flags(self) -> &'static [&'static str] {
        match self {
            Self::Up => hl_core::COMPOSE_UP_FLAGS,
            Self::Down => &["--remove-orphans"],
            Self::Pull | Self::Build | Self::Restart => &[],
        }
    }
}

/// Fully resolved `docker compose` invocation for one stack.
#[derive(Debug, Clone)]
pub struct ComposeInvocation {
    pub project: String,
    pub files: Vec<PathBuf>,
    pub env_file: Option<PathBuf>,
    pub workdir: PathBuf,
}

impl ComposeInvocation {
    /// Builds the `docker compose` argument prefix shared by every action and
    /// by callers that append their own subcommand, such as `ps -q`.
    #[must_use]
    pub fn args_prefix(&self) -> Vec<String> {
        let mut args = vec![
            "compose".to_owned(),
            "--project-name".to_owned(),
            self.project.clone(),
        ];
        for file in &self.files {
            args.push("-f".to_owned());
            args.push(file.display().to_string());
        }
        if let Some(env_file) = &self.env_file {
            args.push("--env-file".to_owned());
            args.push(env_file.display().to_string());
        }
        args
    }

    /// Builds the argument list passed to the `docker` binary.
    #[must_use]
    pub fn args(&self, action: ComposeAction) -> Vec<String> {
        let mut args = self.args_prefix();
        args.push(action.command().to_owned());
        args.extend(action.flags().iter().map(|flag| (*flag).to_owned()));
        args
    }
}

/// Resolves the Compose invocation for a rendered stack.
///
/// An upstream Compose repository is layered with the generated override. All
/// other stacks use the generated standalone file.
pub fn invocation_for_stack(
    layout: &PathLayout,
    stack_name: &str,
    standalone: bool,
) -> ComposeInvocation {
    let mut files = Vec::new();
    if !standalone {
        if let Some(upstream) = source_compose_file(layout, stack_name) {
            files.push(upstream);
        }
        files.push(override_file_path(layout, stack_name));
    } else {
        files.push(standalone_file_path(layout, stack_name));
    }

    ComposeInvocation {
        project: stack_name.to_owned(),
        files,
        env_file: Some(env_file_path(layout, stack_name)),
        workdir: layout.runtime_stack_dir(stack_name),
    }
}

/// Runs `docker compose` and fails on a non-zero exit status.
pub async fn run_compose(
    invocation: &ComposeInvocation,
    action: ComposeAction,
) -> DockerResult<()> {
    let args = invocation.args(action);
    let output = tokio::process::Command::new("docker")
        .args(&args)
        .current_dir(&invocation.workdir)
        .output()
        .await
        .map_err(|source| DockerError::ComposeSpawn {
            command: action.command().to_owned(),
            source,
        })?;

    if output.status.success() {
        return Ok(());
    }

    Err(DockerError::Compose {
        command: action.command().to_owned(),
        status: output.status.code().unwrap_or(-1),
        stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
    })
}
