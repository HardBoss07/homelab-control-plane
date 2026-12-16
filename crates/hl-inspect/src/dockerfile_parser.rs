use std::path::{Path, PathBuf};

use crate::error::{InspectError, InspectResult};
use crate::model::{ContainerUser, InspectedSource, ServiceInfo, SourceStrategy};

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
    service.volume_targets = volume_targets(contents);
    service.user = parse_user(contents);
    inspected.services.push(service);
    Ok(inspected)
}

/// Extracts absolute container paths declared by `VOLUME`, in declaration order.
fn volume_targets(contents: &str) -> Vec<String> {
    let mut targets = Vec::new();
    for instruction in logical_instructions(contents) {
        let Some(rest) = strip_keyword(&instruction, "VOLUME") else {
            continue;
        };
        let list = rest.trim().trim_start_matches('[').trim_end_matches(']');
        for token in list.split([',', ' ']) {
            let target = token.trim().trim_matches('"').trim();
            if target.starts_with('/') && !targets.iter().any(|existing| existing == target) {
                targets.push(target.to_owned());
            }
        }
    }
    targets
}

/// Extracts the effective `USER` directive as a numeric UID and optional GID.
///
/// Unknown non-numeric names return `None` so callers fall back to defaults.
#[must_use]
pub fn parse_user(contents: &str) -> Option<ContainerUser> {
    let mut effective = None;
    for instruction in logical_instructions(contents) {
        if strip_keyword(&instruction, "FROM").is_some() {
            effective = None;
        } else if let Some(user) = strip_keyword(&instruction, "USER") {
            effective = Some(user.to_owned());
        }
    }
    let effective = effective?;
    let spec = effective.split_whitespace().next().unwrap_or("");
    let (user, group) = match spec.split_once(':') {
        Some((user, group)) => (user, Some(group)),
        None => (spec, None),
    };
    let uid = numeric_or_named_uid(user)?;
    let gid = match group {
        Some(group) => Some(numeric_or_named_uid(group)?),
        None => None,
    };
    Some(ContainerUser { uid, gid })
}

fn numeric_or_named_uid(value: &str) -> Option<u32> {
    if let Ok(uid) = value.parse::<u32>() {
        return Some(uid);
    }
    match value {
        "www-data" => Some(33),
        "root" => Some(0),
        "node" => Some(1000),
        "postgres" | "mysql" | "mariadb" | "redis" => Some(999),
        _ => None,
    }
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
