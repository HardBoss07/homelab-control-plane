//! Production host operations backed by systemd, Docker, and the filesystem.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::exec::{OpOutcome, OpResult, WipeHost};
use super::model::{DockerStack, ManagedProject};

/// Real host implementation. Every mutation is explicit and idempotent.
#[derive(Debug, Clone)]
pub struct SystemHost {
    root: PathBuf,
}

impl SystemHost {
    /// Creates a host bound to a control plane root.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    fn remove_project_containers(&mut self, project: &str) -> OpResult {
        let filter = format!("label=com.docker.compose.project={project}");
        let Some(output) = docker_output(&["ps", "-aq", "--filter", &filter]) else {
            return Err("docker ps failed; cannot list project containers".to_owned());
        };
        let ids = output
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>();
        if ids.is_empty() {
            return Ok(OpOutcome::AlreadyAbsent);
        }
        let mut args = vec!["rm".to_owned(), "-f".to_owned()];
        args.extend(ids.into_iter().map(str::to_owned));
        run("docker", &args, None).map(|()| OpOutcome::Done)
    }
}

impl WipeHost for SystemHost {
    fn managed_projects(&self) -> Vec<ManagedProject> {
        let mut projects: BTreeMap<String, BTreeSet<PathBuf>> = BTreeMap::new();
        let format = "{{.Label \"com.docker.compose.project\"}}|\
                      {{.Label \"com.docker.compose.project.config_files\"}}";
        if let Some(output) = docker_output(&["ps", "-a", "--format", format]) {
            for line in output.lines() {
                let Some((project, files)) = line.split_once('|') else {
                    continue;
                };
                let project = project.trim();
                if project.is_empty() {
                    continue;
                }
                for file in files.split(',') {
                    let path = PathBuf::from(file.trim());
                    if path.starts_with(&self.root) {
                        projects.entry(project.to_owned()).or_default().insert(path);
                    }
                }
            }
        }
        let label = "label=homelab-control-plane.managed=true";
        let format = "{{.Label \"com.docker.compose.project\"}}";
        if let Some(output) = docker_output(&["ps", "-a", "--filter", label, "--format", format]) {
            for project in output
                .lines()
                .map(str::trim)
                .filter(|name| !name.is_empty())
            {
                projects.entry(project.to_owned()).or_default();
            }
        }
        projects
            .into_iter()
            .map(|(project, files)| ManagedProject {
                project,
                files: files.into_iter().collect(),
            })
            .collect()
    }

    fn network_attachments(&self, network: &str) -> Vec<String> {
        let format = "{{range .Containers}}{{.Name}}\n{{end}}";
        docker_output(&["network", "inspect", network, "--format", format])
            .map(|output| {
                output
                    .lines()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn project_volumes(&self, project: &str) -> Vec<String> {
        let filter = format!("label=com.docker.compose.project={project}");
        docker_output(&["volume", "ls", "--filter", &filter, "--format", "{{.Name}}"])
            .map(|output| {
                output
                    .lines()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn project_containers(&self, project: &str) -> Vec<String> {
        let filter = format!("label=com.docker.compose.project={project}");
        docker_output(&["ps", "-a", "--filter", &filter, "--format", "{{.Names}}"])
            .map(|output| {
                output
                    .lines()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn stop_unit(&mut self, unit: &str) -> OpResult {
        systemctl("stop", unit)
    }

    fn disable_unit(&mut self, unit: &str) -> OpResult {
        systemctl("disable", unit)
    }

    fn daemon_reload(&mut self) -> OpResult {
        run("systemctl", &["daemon-reload".to_owned()], None).map(|()| OpOutcome::Done)
    }

    fn remove_path(&mut self, path: &Path) -> OpResult {
        let metadata = match fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(OpOutcome::AlreadyAbsent);
            }
            Err(error) => return Err(format!("cannot inspect {}: {error}", path.display())),
        };
        let result = if metadata.is_dir() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        };
        result
            .map(|()| OpOutcome::Done)
            .map_err(|error| format!("cannot remove {}: {error}", path.display()))
    }

    fn compose_down(&mut self, stack: &DockerStack, remove_volumes: bool) -> OpResult {
        if stack.files.is_empty() {
            return self.remove_project_containers(&stack.project);
        }
        let mut args = vec![
            "compose".to_owned(),
            "--project-name".to_owned(),
            stack.project.clone(),
        ];
        for file in &stack.files {
            args.push("-f".to_owned());
            args.push(file.display().to_string());
        }
        args.push("down".to_owned());
        args.push("--remove-orphans".to_owned());
        if remove_volumes {
            args.push("-v".to_owned());
        }
        let workdir = stack.workdir.is_dir().then_some(stack.workdir.as_path());
        run("docker", &args, workdir).map(|()| OpOutcome::Done)
    }

    fn remove_network(&mut self, network: &str) -> OpResult {
        let args = vec!["network".to_owned(), "rm".to_owned(), network.to_owned()];
        match run("docker", &args, None) {
            Ok(()) => Ok(OpOutcome::Done),
            Err(message) if is_missing(&message) => Ok(OpOutcome::AlreadyAbsent),
            Err(message) => Err(message),
        }
    }
}

fn systemctl(action: &str, unit: &str) -> OpResult {
    let args = vec![action.to_owned(), unit.to_owned()];
    match run("systemctl", &args, None) {
        Ok(()) => Ok(OpOutcome::Done),
        Err(message) if is_missing(&message) => Ok(OpOutcome::AlreadyAbsent),
        Err(message) => Err(message),
    }
}

fn docker_output(args: &[&str]) -> Option<String> {
    let output = Command::new("docker").args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn run(program: &str, args: &[String], workdir: Option<&Path>) -> Result<(), String> {
    let mut command = Command::new(program);
    command.args(args);
    if let Some(workdir) = workdir {
        command.current_dir(workdir);
    }
    let output = command
        .output()
        .map_err(|error| format!("failed to run {program}: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    Err(format!(
        "{program} exited with {}: {}",
        output.status.code().unwrap_or(-1),
        stderr.trim()
    ))
}

fn is_missing(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    message.contains("not found")
        || message.contains("no such")
        || message.contains("not loaded")
        || message.contains("not exist")
}
