use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_yaml_ng::{Mapping, Value};

use crate::error::{InspectError, InspectResult};
use crate::model::{InspectedSource, ServiceInfo, SourceStrategy};

/// Candidate filenames for an upstream Compose project, in priority order.
pub const COMPOSE_FILENAMES: [&str; 4] = [
    "docker-compose.yml",
    "docker-compose.yaml",
    "compose.yml",
    "compose.yaml",
];

#[derive(Debug, Deserialize)]
struct ComposeFile {
    #[serde(default)]
    services: BTreeMap<String, Value>,
}

/// Returns the first Compose file present in `dir`.
#[must_use]
pub fn find_compose_file(dir: &Path) -> Option<PathBuf> {
    COMPOSE_FILENAMES
        .iter()
        .map(|name| dir.join(name))
        .find(|path| path.is_file())
}

/// Parses a Compose file from disk into an inspection result.
pub fn parse_compose_file(path: &Path) -> InspectResult<InspectedSource> {
    let contents = std::fs::read_to_string(path).map_err(|source| InspectError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    parse_compose_str(&contents)
}

/// Parses Compose YAML text into an inspection result.
pub fn parse_compose_str(contents: &str) -> InspectResult<InspectedSource> {
    let compose: ComposeFile = serde_yaml_ng::from_str(contents)?;
    let mut inspected = InspectedSource::new(SourceStrategy::ComposeRepo);

    for (name, service) in compose.services {
        let Some(map) = service.as_mapping() else {
            continue;
        };
        let image = get_string(map, "image");
        let mut info = ServiceInfo::new(name, image);

        if let Some(ports) = map
            .get(Value::String("ports".to_owned()))
            .and_then(Value::as_sequence)
        {
            info.ports = ports.iter().filter_map(parse_port_value).collect();
            info.ports.sort_unstable();
            info.ports.dedup();
        }

        if let Some(volumes) = map
            .get(Value::String("volumes".to_owned()))
            .and_then(Value::as_sequence)
        {
            for volume in volumes {
                if let Some((source, target)) = parse_volume_value(volume) {
                    if let Some(source) = source {
                        info.volume_sources.push(source);
                    }
                    info.volume_targets.push(target);
                }
            }
        }

        inspected.services.push(info);
    }

    Ok(inspected)
}

fn get_string(map: &Mapping, key: &str) -> Option<String> {
    map.get(Value::String(key.to_owned()))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(ToOwned::to_owned)
}

fn parse_port_value(value: &Value) -> Option<u16> {
    match value {
        Value::Number(number) => number.as_u64().and_then(|port| u16::try_from(port).ok()),
        Value::String(spec) => parse_port_spec(spec),
        Value::Mapping(map) => map
            .get(Value::String("target".to_owned()))
            .and_then(parse_port_value),
        _ => None,
    }
}

fn parse_port_spec(spec: &str) -> Option<u16> {
    let without_protocol = spec.split('/').next().unwrap_or(spec);
    let container_port = without_protocol
        .rsplit(':')
        .next()
        .unwrap_or(without_protocol);
    let first_in_range = container_port.split('-').next().unwrap_or(container_port);
    first_in_range.trim().parse::<u16>().ok()
}

fn parse_volume_value(value: &Value) -> Option<(Option<String>, String)> {
    match value {
        Value::String(spec) => {
            let parts: Vec<&str> = spec.split(':').collect();
            match parts.as_slice() {
                [target] => non_empty(target).map(|target| (None, target)),
                [source, target, ..] => non_empty(target).map(|target| (non_empty(source), target)),
                [] => None,
            }
        }
        Value::Mapping(map) => {
            let target = get_string(map, "target")?;
            Some((get_string(map, "source"), target))
        }
        _ => None,
    }
}

fn non_empty(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}
