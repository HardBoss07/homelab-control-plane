use std::path::{Path, PathBuf};

use crate::error::{InspectError, InspectResult};
use crate::model::{InspectedSource, ServiceInfo, SourceStrategy};

/// Candidate filenames for a build definition, in priority order.
pub const DOCKERFILE_NAMES: [&str; 2] = ["Dockerfile", "Containerfile"];

/// Returns the first Dockerfile present in `dir`.
#[must_use]
pub fn find_dockerfile(dir: &Path) -> Option<PathBuf> {
    DOCKERFILE_NAMES
        .iter()
        .map(|name| dir.join(name))
        .find(|path| path.is_file())
}

/// Parses a Dockerfile from disk and reports its `EXPOSE` ports.
pub fn parse_dockerfile_file(path: &Path) -> InspectResult<InspectedSource> {
    let contents = std::fs::read_to_string(path).map_err(|source| InspectError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    parse_dockerfile_str(&contents)
}

/// Parses Dockerfile text and reports a single build service with `EXPOSE` ports.
pub fn parse_dockerfile_str(contents: &str) -> InspectResult<InspectedSource> {
    let mut inspected = InspectedSource::new(SourceStrategy::DockerfileRepo);
    let mut service = ServiceInfo::new("app", None);
    service.ports = exposed_ports(contents);
    inspected.services.push(service);
    Ok(inspected)
}

/// Extracts container ports declared by `EXPOSE`, including line continuations.
#[must_use]
pub fn exposed_ports(contents: &str) -> Vec<u16> {
    let mut ports = Vec::new();
    for instruction in logical_instructions(contents) {
        let Some(rest) = strip_keyword(&instruction, "EXPOSE") else {
            continue;
        };
        for token in rest.split_whitespace() {
            let without_protocol = token.split('/').next().unwrap_or(token);
            if let Ok(port) = without_protocol.parse::<u16>() {
                ports.push(port);
            }
        }
    }
    ports.sort_unstable();
    ports.dedup();
    ports
}

fn logical_instructions(contents: &str) -> Vec<String> {
    let mut instructions = Vec::new();
    let mut current = String::new();
    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let continued = line.ends_with('\\');
        let fragment = line.trim_end_matches('\\').trim();
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(fragment);
        if !continued {
            instructions.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        instructions.push(current);
    }
    instructions
}

fn strip_keyword<'a>(instruction: &'a str, keyword: &str) -> Option<&'a str> {
    let rest = instruction.strip_prefix(keyword)?;
    if rest.starts_with(char::is_whitespace) || rest.is_empty() {
        Some(rest.trim())
    } else {
        None
    }
}
